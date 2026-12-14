// Command build prepares an isolated copy of the pinned minivpn module.
// Run from localproxy with go run ./build on the host OS.
package main

import (
	"encoding/json"
	"flag"
	"fmt"
	"log"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strings"
)

func must(err error) {
	if err != nil {
		log.Fatal(err)
	}
}
func run(args ...string) string {
	cmd := exec.Command("go", args...)
	cmd.Stderr = os.Stderr
	out, err := cmd.Output()
	must(err)
	return strings.TrimSpace(string(out))
}
func patch(path string, changes ...string) {
	b, err := os.ReadFile(path)
	must(err)
	s := string(b)
	for i := 0; i < len(changes); i += 2 {
		if strings.Count(s, changes[i]) != 1 {
			log.Fatalf("unexpected minivpn source: %s", path)
		}
		s = strings.Replace(s, changes[i], changes[i+1], 1)
	}
	must(os.Chmod(path, 0644))
	must(os.WriteFile(path, []byte(s), 0644))
}
func main() {
	output := flag.String("o", "", "binary output path")
	flag.Parse()
	const dep = "github.com/ooni/minivpn"
	const out = "../target"
	must(os.MkdirAll(out, 0755))
	var mod struct{ Dir, Version string }
	must(json.Unmarshal([]byte(run("mod", "download", "-json", dep)), &mod))
	if mod.Version != "v0.0.7" || mod.Dir == "" {
		log.Fatal("review minivpn compatibility")
	}
	// Use a fresh tree on every build to avoid stale or read-only cache files.
	tmp, err := os.MkdirTemp(out, "vpn-src-")
	must(err)
	defer os.RemoveAll(tmp)
	must(os.CopyFS(tmp, os.DirFS(mod.Dir)))
	patch(filepath.Join(tmp, "internal/tlssession/tlshandshake.go"),
		"opts.Roots = pinner.authority()",
		`opts.Roots = pinner.authority()
 opts.Intermediates = x509.NewCertPool()
 for _, der := range rawCerts[1:] {
 crt, err := x509.ParseCertificate(der)
 if err != nil { return err }
 opts.Intermediates.AddCert(crt)
 }`)
	// SoftEther CBC uses DATA_V1 with no peer-id field.
	patch(filepath.Join(tmp, "internal/datachannel/write.go"),
		"out.WriteByte(opcodeAndKeyHeader(session))", "out.WriteByte(byte(model.P_DATA_V1)<<3 | byte(session.CurrentKeyID())&7)",
		"bytesx.WriteUint24(out, uint32(session.TunnelInfo().PeerID))", "")
	patch(filepath.Join(tmp, "internal/datachannel/service.go"), `"encoding/hex"`, "", "fmt.Println(hex.Dump(decrypted))", "")
	for _, ext := range []string{"mod", "sum"} {
		data, err := os.ReadFile("go." + ext)
		must(err)
		must(os.WriteFile(filepath.Join(tmp, "local."+ext), data, 0644))
	}
	mf := "-modfile=" + filepath.Join(tmp, "local.mod")
	run("mod", "edit", mf, "-replace="+dep+"="+filepath.ToSlash(tmp))
	if *output == "" {
		*output = out + "/vespero-local"
		if runtime.GOOS == "windows" {
			*output += ".exe"
		}
	}
	must(os.Setenv("CGO_ENABLED", "0"))
	fmt.Println(run("test", "-buildvcs=false", mf, "."))
	run("build", "-buildvcs=false", mf, "-o", *output, ".")
	fmt.Println("Built", *output)
}
