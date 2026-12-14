package main

import (
	"context"
	"encoding/base64"
	"errors"
	"github.com/ooni/minivpn/pkg/config"
	"io"
	"net"
	"net/http"
	"net/http/httptest"
	"net/url"
	"testing"
	"time"
)

func TestNoFallback(t *testing.T) {
	for _, method := range []string{"GET", "CONNECT"} {
		called := false
		p := proxy(func(_ context.Context, _, addr string) (net.Conn, error) {
			called = true
			return nil, errors.New("offline")
		})
		w := httptest.NewRecorder()
		target := "http://example.org/"
		if method == "CONNECT" {
			target = "example.org:443"
		}
		p.ServeHTTP(w, httptest.NewRequest(method, target, nil))
		if !called || w.Code != 502 {
			t.Fatal(method, w.Code)
		}
	}
}
func TestConnect(t *testing.T) {
	srv := httptest.NewServer(proxy(func(_ context.Context, _, addr string) (net.Conn, error) {
		if addr != "example.org:443" {
			return nil, errors.New(addr)
		}
		a, b := net.Pipe()
		go func() { defer b.Close(); io.Copy(b, b) }()
		return a, nil
	}))
	defer srv.Close()
	u, _ := url.Parse(srv.URL)
	c, e := (outer{u}).DialContext(context.Background(), "tcp", "example.org:443")
	if e != nil {
		t.Fatal(e)
	}
	defer c.Close()
	c.SetDeadline(time.Now().Add(time.Second))
	c.Write([]byte("abc"))
	b := make([]byte, 3)
	if _, e = io.ReadFull(c, b); e != nil || string(b) != "abc" {
		t.Fatal(e)
	}
}
func TestProfile(t *testing.T) {
	s := "proto tcp\nremote 1.2.3.4 443\ncipher AES-128-CBC\nauth SHA1\n<ca>a</ca><cert>b</cert><key>c</key>"
	data := base64.StdEncoding.EncodeToString([]byte(s))
	if profile("1.2.3.4", data) == nil || profile("127.0.0.1", data) != nil || profile("1.2.3.5", data) != nil {
		t.Fatal("endpoint validation")
	}
}

func TestSelect(t *testing.T) {
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	c := &controller{state: status{Nodes: []string{"1.2.3.4"}, Exit: "1.1.1.1"}, cancel: cancel, wake: make(chan struct{}, 1)}
	srv := httptest.NewServer(c)
	defer srv.Close()
	for _, tc := range []struct {
		ip, header string
		want       int
	}{
		{"1.2.3.4", "", 403}, {"127.0.0.1", "1", 400}, {"1.2.3.4", "1", 202},
	} {
		req, _ := http.NewRequest("POST", srv.URL+"/select?ip="+tc.ip, nil)
		req.Header.Set("X-Vespero", tc.header)
		res, e := srv.Client().Do(req)
		if e != nil {
			t.Fatal(e)
		}
		res.Body.Close()
		if res.StatusCode != tc.want {
			t.Fatal(res.Status)
		}
	}
	c.mu.Lock()
	defer c.mu.Unlock()
	if ctx.Err() == nil || c.state.Selected != "1.2.3.4" || c.state.Exit != "" {
		t.Fatal(c.state)
	}
}

func TestLocalPageThroughExplicitProxy(t *testing.T) {
	c := &controller{state: status{Nodes: []string{"1.2.3.4"}}, wake: make(chan struct{}, 1)}
	srv := httptest.NewServer(c)
	defer srv.Close()
	u, _ := url.Parse(srv.URL)
	tr := &http.Transport{Proxy: http.ProxyURL(u)}
	defer tr.CloseIdleConnections()
	client := http.Client{Transport: tr, Timeout: 3 * time.Second}
	for _, tc := range []struct {
		method, target string
		code           int
	}{
		{"GET", srv.URL + "/", 200}, {"GET", srv.URL + "/status", 200},
		{"POST", srv.URL + "/select?ip=1.2.3.4", 202},
		{"GET", "http://example.org/status", 503},
	} {
		req, _ := http.NewRequest(tc.method, tc.target, nil)
		req.Header.Set("X-Vespero", "1")
		res, err := client.Do(req)
		if err != nil {
			t.Fatal(err)
		}
		res.Body.Close()
		if res.StatusCode != tc.code {
			t.Fatal(tc.target, res.Status)
		}
	}
}

func TestCountrySelection(t *testing.T) {
	jp := &config.OpenVPNOptions{Remote: "1.1.1.1"}
	kr := &config.OpenVPNOptions{Remote: "2.2.2.2"}
	c := controller{list: []relay{{kr, "KR", 20}, {jp, "JP", 10}}, state: status{AutoCountry: "JP"}}
	if c.pick(1) != jp {
		t.Fatal("automatic selection left JP")
	}
	c.state.Selected = kr.Remote
	if c.pick(0) != kr {
		t.Fatal("manual selection did not cross countries")
	}
	c.state.Selected = ""
	c.list = c.list[:1]
	if c.pick(0) != nil {
		t.Fatal("fallback to another country")
	}
}

func TestLatency(t *testing.T) {
	for raw, want := range map[string]int{" 15 ": 15, "-": 0, "": 0, "-1": 0, "0": 0} {
		if parsePing(raw) != want {
			t.Fatal(raw)
		}
	}
	c := controller{state: status{HTTPSMS: 37, CheckedAt: 1, PingMS: map[string]int{"1.2.3.4": 8}}}
	c.clear()
	if c.state.HTTPSMS != 0 || c.state.CheckedAt != 0 || c.state.PingMS["1.2.3.4"] != 8 {
		t.Fatal(c.state)
	}
}
