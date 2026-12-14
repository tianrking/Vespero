package main

import (
	"bufio"
	"context"
	"encoding/base64"
	"encoding/csv"
	"errors"
	"flag"
	"fmt"
	"github.com/ooni/minivpn/pkg/config"
	"github.com/ooni/minivpn/pkg/tunnel"
	"golang.zx2c4.com/wireguard/tun/netstack"
	"io"
	"log"
	"net"
	"net/http"
	"net/http/httputil"
	"net/netip"
	"net/url"
	"regexp"
	"strconv"
	"strings"
	"time"
)

var upstream = flag.String("upstream", "", "HTTP CONNECT proxy, e.g. http://127.0.0.1:7890")
var country = flag.String("country", "JP", "VPN Gate country code")
var port = flag.Uint("port", 8888, "loopback HTTP proxy port")
var node = flag.String("node", "", "optional exact VPN Gate IPv4")

// Only accept the inline material and transport supported by this backend.
func profile(ip, encoded string) *config.OpenVPNOptions {
	a, e := netip.ParseAddr(ip)
	if e != nil || !a.Is4() || !a.IsGlobalUnicast() || a.IsPrivate() {
		return nil
	}
	b, e := base64.StdEncoding.DecodeString(encoded)
	if e != nil {
		return nil
	}
	s := strings.ReplaceAll(string(b), "\r", "")
	field := func(k string) string {
		m := regexp.MustCompile("(?m)^" + k + "[ \\t]+(.+)$").FindStringSubmatch(s)
		if len(m) < 2 {
			return ""
		}
		return strings.TrimSpace(m[1])
	}
	block := func(k string) []byte {
		_, x, ok := strings.Cut(s, "<"+k+">")
		v, _, end := strings.Cut(x, "</"+k+">")
		if !ok || !end {
			return nil
		}
		return []byte(strings.TrimSpace(v) + "\n")
	}
	remote := strings.Fields(field("remote"))
	if len(remote) < 2 || remote[0] != ip || field("proto") != "tcp" || field("cipher") != "AES-128-CBC" || field("auth") != "SHA1" {
		return nil
	}
	p, e := strconv.ParseUint(remote[1], 10, 16)
	if e != nil || p == 0 {
		return nil
	}
	o := &config.OpenVPNOptions{Remote: ip, Port: remote[1], Proto: config.ProtoTCP, Cipher: "AES-128-CBC", Auth: "SHA1", CA: block("ca"), Cert: block("cert"), Key: block("key")}
	if o.CA == nil || o.Cert == nil || o.Key == nil {
		return nil
	}
	return o
}

type outer struct{ proxy *url.URL }

func (d outer) DialContext(ctx context.Context, network, addr string) (net.Conn, error) {
	var dial net.Dialer
	if d.proxy == nil {
		return dial.DialContext(ctx, network, addr)
	}
	c, e := dial.DialContext(ctx, "tcp", d.proxy.Host)
	if e != nil {
		return nil, e
	}
	c.SetDeadline(time.Now().Add(10 * time.Second))
	req := &http.Request{Method: "CONNECT", URL: &url.URL{Opaque: addr}, Host: addr}
	if e = req.Write(c); e == nil {
		var resp *http.Response
		resp, e = http.ReadResponse(bufio.NewReader(c), req)
		if e == nil && resp.StatusCode == 200 {
			c.SetDeadline(time.Time{})
			return c, nil
		}
		if e == nil {
			e = errors.New(resp.Status)
		}
	}
	c.Close()
	return nil, e
}

type relay struct {
	*config.OpenVPNOptions
	region string
	ping   int
}

func parsePing(value string) int {
	n, err := strconv.Atoi(strings.TrimSpace(value))
	if err != nil || n <= 0 {
		return 0
	}
	return n
}

func catalog(d outer) ([]relay, error) {
	tr := &http.Transport{Proxy: http.ProxyURL(d.proxy), DisableKeepAlives: true}
	cl := http.Client{Transport: tr, Timeout: 25 * time.Second}
	res, e := cl.Get("https://www.vpngate.net/api/iphone/")
	if e != nil {
		return nil, e
	}
	defer res.Body.Close()
	if res.StatusCode != 200 {
		return nil, errors.New(res.Status)
	}
	r := csv.NewReader(io.LimitReader(res.Body, 16<<20))
	r.FieldsPerRecord = -1
	var out []relay
	seen := make(map[string]bool)
	codePattern := regexp.MustCompile("^[A-Z]{2}$")
	for {
		row, e := r.Read()
		if e == io.EOF {
			break
		}
		if e != nil {
			return nil, e
		}
		if len(row) == 15 && !seen[row[1]] {
			code := strings.ToUpper(strings.TrimSpace(row[6]))
			if !codePattern.MatchString(code) {
				continue
			}
			if o := profile(row[1], row[14]); o != nil {
				out = append(out, relay{o, code, parsePing(row[3])})
				seen[row[1]] = true
			}
		}
	}
	if len(out) == 0 {
		return nil, errors.New("no compatible TCP nodes")
	}
	return out, nil
}

type dialFunc func(context.Context, string, string) (net.Conn, error)

func proxy(dial dialFunc) http.Handler {
	tr := &http.Transport{DialContext: dial, ResponseHeaderTimeout: 45 * time.Second, IdleConnTimeout: 60 * time.Second}
	forward := httputil.ReverseProxy{Transport: tr, Rewrite: func(p *httputil.ProxyRequest) { p.Out.Header.Del("Proxy-Authorization") }}
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Method != "CONNECT" {
			if r.URL.Scheme != "http" || r.URL.Host == "" {
				http.Error(w, "absolute HTTP URL required", 400)
				return
			}
			forward.ServeHTTP(w, r)
			return
		}
		dst, e := dial(r.Context(), "tcp", r.Host)
		if e != nil {
			http.Error(w, "VPN unavailable", 502)
			return
		}
		defer dst.Close()
		src, b, e := w.(http.Hijacker).Hijack()
		if e != nil {
			return
		}
		defer src.Close()
		src.SetDeadline(time.Time{})
		if _, e = io.WriteString(src, "HTTP/1.1 200 Connection Established\r\n\r\n"); e != nil {
			return
		}
		go func() { io.Copy(dst, b.Reader); dst.Close() }()
		io.Copy(src, dst)
	})
}

func run(life context.Context, publish func(http.Handler, string, int64), d outer, o *config.OpenVPNOptions) error {
	ctx, cancel := context.WithTimeout(life, 18*time.Second)
	defer cancel()
	vpn, e := tunnel.Start(ctx, d, config.NewConfig(config.WithOpenVPNOptions(o)))
	if e != nil {
		return e
	}
	defer vpn.Close()
	ip, e := netip.ParseAddr(vpn.LocalAddr().String())
	if e != nil {
		return e
	}
	dev, stack, e := netstack.CreateNetTUN([]netip.Addr{ip}, []netip.Addr{netip.MustParseAddr("1.1.1.1"), netip.MustParseAddr("8.8.8.8")}, 1350)
	if e != nil {
		return e
	}
	defer dev.Close()
	lost := make(chan error, 4)
	done := make(chan struct{})
	defer close(done)
	// OpenVPN keepalive, independent of browser traffic.
	go func() {
		t := time.NewTicker(3 * time.Second)
		defer t.Stop()
		for {
			select {
			case <-done:
				return
			case <-t.C:
				_, err := vpn.Write([]byte{0x2a, 0x18, 0x7b, 0xf3, 0x64, 0x1e, 0xb4, 0xcb, 0x07, 0xed, 0x2d, 0x0a, 0x98, 0x1f, 0xc7, 0x48})
				if err != nil {
					lost <- err
					return
				}
			}
		}
	}()
	go func() {
		buf := [][]byte{make([]byte, 65535)}
		sizes := make([]int, 1)
		for {
			_, err := dev.Read(buf, sizes, 0)
			if err == nil {
				_, err = vpn.Write(append([]byte(nil), buf[0][:sizes[0]]...))
			}
			if err != nil {
				lost <- err
				return
			}
		}
	}()
	go func() {
		buf := make([]byte, 65535)
		for {
			n, err := vpn.Read(buf)
			if err == nil {
				_, err = dev.Write([][]byte{buf[:n]}, 0)
			}
			if err != nil {
				lost <- err
				return
			}
		}
	}()
	dial := func(ctx context.Context, _, addr string) (net.Conn, error) {
		ctx, cancel := context.WithTimeout(ctx, 15*time.Second)
		defer cancel()
		stop := context.AfterFunc(life, cancel)
		defer stop()
		c, err := stack.DialContext(ctx, "tcp4", addr)
		if err != nil {
			return nil, err
		}
		return &boundConn{c, context.AfterFunc(life, func() { c.Close() })}, nil
	}
	tr := &http.Transport{DialContext: dial, DisableKeepAlives: true}
	handler := proxy(dial)
	check := func() error {
		cl := http.Client{Transport: tr, Timeout: 18 * time.Second}
		req, _ := http.NewRequestWithContext(life, "GET", "https://api.ipify.org", nil)
		started := time.Now()
		res, e := cl.Do(req)
		if e != nil {
			return e
		}
		defer res.Body.Close()
		b, e := io.ReadAll(io.LimitReader(res.Body, 64))
		if e != nil {
			return e
		}
		exit, e := netip.ParseAddr(strings.TrimSpace(string(b)))
		if e != nil {
			return e
		}
		publish(handler, exit.String(), max(1, time.Since(started).Milliseconds()))
		log.Printf("VPN exit %s", exit)
		return nil
	}
	if e = check(); e != nil {
		return e
	}
	tick := time.NewTicker(2 * time.Minute)
	defer tick.Stop()
	for {
		select {
		case <-life.Done():
			return life.Err()
		case e := <-lost:
			return e
		case <-tick.C:
			if e := check(); e != nil {
				return e
			}
		}
	}
}
func main() {
	flag.Parse()
	var d outer
	if *upstream != "" {
		u, e := url.Parse(*upstream)
		if e != nil || u.Scheme != "http" || u.Hostname() == "" || u.Port() == "" || u.User != nil {
			log.Fatal("expected http://host:port")
		}
		d.proxy = u
	}
	serve(d, fmt.Sprintf("127.0.0.1:%d", *port))
}
