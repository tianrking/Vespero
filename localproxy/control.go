package main

import (
	"context"
	_ "embed"
	"encoding/json"
	"log"
	"net"
	"net/http"
	"strings"
	"sync"
	"time"

	"github.com/ooni/minivpn/pkg/config"
)

//go:embed index.html
var page []byte

//go:embed flags.css
var flags []byte

type boundConn struct {
	net.Conn
	stop func() bool
}

func (c *boundConn) Close() error { c.stop(); return c.Conn.Close() }

type status struct {
	PingMS                                  map[string]int
	CatalogAt                               int64
	HTTPSMS, CheckedAt                      int64
	Regions                                 map[string]string
	AutoCountry                             string
	Nodes                                   []string
	Selected, Entry, Exit, Message, Country string
}
type controller struct {
	list   []relay
	mu     sync.Mutex
	state  status
	active http.Handler
	cancel context.CancelFunc
	wake   chan struct{}
}

func (c *controller) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	// Explicit HTTP proxies receive absolute URLs, including for our own UI
	// when a client has no loopback bypass.
	local := r.Context().Value(http.LocalAddrContextKey).(net.Addr).String()
	self := r.Host == local && (!r.URL.IsAbs() || (r.URL.Scheme == "http" && r.URL.Host == local))
	if r.Method == "CONNECT" && r.Host == local {
		http.Error(w, "use HTTP for the local UI", 400)
		return
	}
	if !self && (r.Method == "CONNECT" || r.URL.IsAbs()) {
		c.mu.Lock()
		h := c.active
		c.mu.Unlock()
		if h == nil {
			http.Error(w, "VPN offline", 503)
			return
		}
		h.ServeHTTP(w, r)
		return
	}
	if !self {
		http.Error(w, "invalid host", 403)
		return
	}
	w.Header().Set("Cache-Control", "no-store")
	w.Header().Set("Content-Security-Policy", "default-src 'self'; script-src 'unsafe-inline'; img-src 'self' data:; style-src 'self' 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'")
	switch {
	case r.Method == "GET" && r.URL.Path == "/":
		w.Header().Set("Content-Type", "text/html; charset=utf-8")
		w.Write(page)
	case r.Method == "GET" && r.URL.Path == "/flags.css":
		w.Header().Set("Content-Type", "text/css")
		w.Write(flags)
	case r.Method == "GET" && r.URL.Path == "/status":
		c.mu.Lock()
		s := c.state
		c.mu.Unlock()
		w.Header().Set("Content-Type", "application/json")
		json.NewEncoder(w).Encode(s)
	case r.Method == "POST" && r.URL.Path == "/select":
		if r.Header.Get("X-Vespero") != "1" || (r.Header.Get("Origin") != "" && r.Header.Get("Origin") != "http://"+r.Host) {
			http.Error(w, "forbidden", 403)
			return
		}
		ip := r.URL.Query().Get("ip")
		c.mu.Lock()
		defer c.mu.Unlock()
		valid := ip == "auto"
		for _, v := range c.state.Nodes {
			if ip == v {
				valid = true
				break
			}
		}
		if !valid {
			http.Error(w, "unknown node", 400)
			return
		}
		if ip == "auto" {
			ip = ""
		}
		c.state.Selected = ip
		c.clear()
		c.state.Message = "切换中"
		if c.cancel != nil {
			c.cancel()
		}
		select {
		case c.wake <- struct{}{}:
		default:
		}
		w.WriteHeader(202)
	default:
		http.NotFound(w, r)
	}
}

func (c *controller) clear() {
	c.active = nil
	c.state.Entry = ""
	c.state.Exit = ""
	c.state.HTTPSMS, c.state.CheckedAt = 0, 0
}

func (c *controller) refresh(d outer) {
	for {
		nodes, err := catalog(d)
		if err != nil {
			log.Print(err)
			time.Sleep(20 * time.Second)
			continue
		}
		ips := make([]string, 0, len(nodes))
		regions := make(map[string]string, len(nodes))
		ping := make(map[string]int, len(nodes))
		for _, o := range nodes {
			ips = append(ips, o.Remote)
			regions[o.Remote] = o.region
			if o.ping > 0 {
				ping[o.Remote] = o.ping
			}
		}
		c.mu.Lock()
		c.list = nodes
		c.state.Nodes = ips
		c.state.Regions = regions
		c.state.PingMS = ping
		c.state.CatalogAt = time.Now().UnixMilli()
		if c.cancel == nil {
			select {
			case c.wake <- struct{}{}:
			default:
			}
		}
		c.mu.Unlock()
		time.Sleep(5 * time.Minute)
	}
}

// A manual IP can be in any listed country. Automatic retries stay in
// the requested country, even if its last relay disappears.
func (c *controller) pick(next int) *config.OpenVPNOptions {
	var matches []*config.OpenVPNOptions
	for _, o := range c.list {
		if c.state.Selected != "" {
			if o.Remote == c.state.Selected {
				return o.OpenVPNOptions
			}
		} else if o.region == c.state.AutoCountry {
			matches = append(matches, o.OpenVPNOptions)
		}
	}
	if len(matches) == 0 {
		return nil
	}
	return matches[next%len(matches)]
}

func (c *controller) loop(d outer) {
	go c.refresh(d)
	next := 0
	for {
		c.mu.Lock()
		select {
		case <-c.wake:
			next = 0
		default:
		}
		chosen := c.pick(next)
		next++
		if chosen == nil {
			c.state.Message = "节点暂不可用，等待刷新"
			c.mu.Unlock()
			select {
			case <-c.wake:
			case <-time.After(20 * time.Second):
				next = 0
			}
			continue
		}
		ctx, cancel := context.WithCancel(context.Background())
		c.cancel = cancel
		c.state.Entry = chosen.Remote
		c.state.Country = c.state.Regions[chosen.Remote]
		c.state.Message = "连接中"
		c.mu.Unlock()
		log.Print("Connecting ", chosen.Remote)
		err := run(ctx, func(h http.Handler, exit string, elapsed int64) {
			c.mu.Lock()
			defer c.mu.Unlock()
			if ctx.Err() == nil {
				c.active = h
				c.state.Exit = exit
				c.state.HTTPSMS = elapsed
				c.state.CheckedAt = time.Now().UnixMilli()
				c.state.Message = "已连接"
			}
		}, d, chosen)
		log.Print(err)
		c.mu.Lock()
		switched := ctx.Err() != nil
		cancel()
		c.cancel = nil
		c.clear()
		if !switched {
			c.state.Message = "连接失败，正在重试"
		}
		c.mu.Unlock()
		if !switched {
			select {
			case <-c.wake:
			case <-time.After(3 * time.Second):
			}
		}
	}
}

func serve(d outer, addr string) {
	ln, e := net.Listen("tcp4", addr)
	if e != nil {
		log.Fatal(e)
	}
	c := &controller{state: status{Selected: *node, Country: strings.ToUpper(*country), AutoCountry: strings.ToUpper(*country), Message: "获取节点中"}, wake: make(chan struct{}, 1)}
	go c.loop(d)
	log.Printf("HTTP proxy and selector http://%s/", ln.Addr())
	srv := http.Server{Handler: c, ReadHeaderTimeout: 10 * time.Second, IdleTimeout: 90 * time.Second}
	log.Fatal(srv.Serve(ln))
}
