package memo

import (
	"bytes"
	"context"
	"encoding/json"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

func pilot(t *testing.T, c *testEnv, users ...string) *testEnv {
	t.Helper()
	cfg := c.api.cfg
	cfg.BootstrapDir, cfg.BootstrapUsers = filepath.Join(t.TempDir(), "jobs"), users
	api, e := New(c.store, cfg)
	if e != nil {
		t.Fatal(e)
	}
	ts := httptest.NewServer(api.Handler())
	t.Cleanup(func() { _ = api.Shutdown(context.Background()); ts.Close() })
	return &testEnv{c.store, api, ts, c.epoch}
}

func TestBootstrapImmutablePagesAndAuthorization(t *testing.T) {
	old := setup(t)
	a := old.account(t, "bootstrap-a")
	b := old.account(t, "bootstrap-b")
	c := old.account(t, "bootstrap-c")
	p := pilot(t, old, a.UserID, c.UserID)
	login := func(device string) Session {
		t.Helper()
		status, raw, _ := p.request("POST", "/v1/auth/login", "", map[string]string{
			"username": "bootstrap-a", "password": "correct long password", "device_id": device, "device_name": "QA",
		})
		var session Session
		if status != 200 || json.Unmarshal(raw, &session) != nil {
			t.Fatal("synthetic login failed", status)
		}
		return session
	}
	code, raw, _ := old.request("GET", "/v1/sync/status", a.Token, nil)
	if code != 200 || bytes.Contains(raw, []byte("capabilities")) {
		t.Fatal("default-off status advertises new capability")
	}
	code, raw, _ = p.request("GET", "/v1/sync/status", a.Token, nil)
	if code != 200 || !bytes.Contains(raw, []byte("bootstrap_snapshot_v1")) {
		t.Fatal("pilot missing capability")
	}
	for _, test := range []struct {
		token  string
		status int
	}{{b.Token, 404}, {"", 401}} {
		code, _, _ = p.request("POST", "/v1/sync/bootstrap", test.token, map[string]string{"epoch": p.epoch, "request_id": uuid()})
		if code != test.status {
			t.Fatalf("authorization %d, want %d", code, test.status)
		}
	}
	code, _, _ = p.request("POST", "/v1/sync/bootstrap", a.Token, []byte(`{"epoch":"`+p.epoch+`","epoch":"`+p.epoch+`","request_id":"`+uuid()+`"}`))
	if code != 400 {
		t.Fatal("duplicate accepted", code)
	}

	var ops []Operation
	for i := 0; i < 51; i++ {
		ops = append(ops, Operation{OpID: uuid(), NoteID: uuid(), BaseRev: "0", Content: "synthetic marker"})
	}
	p.push(t, a, ops[:50]...)
	p.push(t, a, ops[50:]...)
	request := map[string]string{"epoch": p.epoch, "request_id": uuid()}
	code, raw, headers := p.request("POST", "/v1/sync/bootstrap", a.Token, request)
	var m bootstrapManifest
	if code != 200 || json.Unmarshal(raw, &m) != nil || m.H != "51" || m.Rows != 51 || m.Pages != 2 || headers.Get("Cache-Control") != "no-store" {
		t.Fatal("invalid manifest", code)
	}
	code, manifest, _ := p.request("POST", "/v1/sync/bootstrap", a.Token, request)
	if code != 200 || !bytes.Equal(manifest, raw) {
		t.Fatal("repeat POST not idempotent")
	}
	code, _, headers = p.request("POST", "/v1/sync/bootstrap", a.Token, map[string]string{"epoch": p.epoch, "request_id": uuid()})
	if code != 429 || headers.Get("Retry-After") == "" {
		t.Fatal("session quota not enforced")
	}
	first := "/v1/sync/bootstrap/" + m.ID + "/pages/0?epoch=" + p.epoch
	second := strings.Replace(first, "/pages/0?", "/pages/1?", 1)
	code, raw, _ = p.request("GET", first, a.Token, nil)
	if code != 200 {
		t.Fatal("page unavailable", code)
	}
	var one struct {
		Notes []Note `json:"notes"`
	}
	if e := json.Unmarshal(raw, &one); e != nil || len(one.Notes) != 50 {
		t.Fatal("first page shape", e)
	}
	p.push(t, a, Operation{OpID: uuid(), NoteID: one.Notes[0].ID, BaseRev: "1", Content: "different current state"})
	code, repeated, _ := p.request("GET", first, a.Token, nil)
	if code != 200 || !bytes.Equal(raw, repeated) {
		t.Fatal("authoritative write mutated snapshot")
	}
	code, raw, _ = p.request("GET", second, a.Token, nil)
	var last struct {
		Notes []Note `json:"notes"`
	}
	if code != 200 || json.Unmarshal(raw, &last) != nil || len(last.Notes) != 1 || one.Notes[49].ID >= last.Notes[0].ID {
		t.Fatal("page boundary", code)
	}
	other := login(uuid())
	for _, token := range []string{b.Token, c.Token, other.Token} {
		if code, _, _ = p.request("GET", first, token, nil); code != 404 {
			t.Fatalf("cross-session page: %d", code)
		}
	}
	fresh := login(a.DeviceID)
	if code, _, _ = p.request("GET", first, a.Token, nil); code != 401 {
		t.Fatalf("old token: %d", code)
	}
	if code, _, _ = p.request("GET", first, fresh.Token, nil); code != 404 {
		t.Fatalf("new token inherited job: %d", code)
	}
	p.api.bootstrap.mu.Lock()
	p.api.bootstrap.jobs[m.ID].deadline = time.Time{}
	p.api.bootstrap.sweep(time.Now())
	p.api.bootstrap.mu.Unlock()
	if _, err := os.Stat(p.api.bootstrap.path(m.ID)); !os.IsNotExist(err) {
		t.Fatal("expiry did not clean job")
	}

	code, raw, _ = p.request("POST", "/v1/sync/bootstrap", c.Token, map[string]string{"epoch": p.epoch, "request_id": uuid()})
	if code != 200 || json.Unmarshal(raw, &m) != nil || m.H != "0" || m.Rows != 0 || m.Pages != 0 {
		t.Fatal("empty account", code)
	}
	if e := p.api.Shutdown(context.Background()); e != nil {
		t.Fatal(e)
	}
	code, raw, _ = p.request("GET", "/v1/sync/status", c.Token, nil)
	if code != 200 || bytes.Contains(raw, []byte("capabilities")) {
		t.Fatal("shutdown did not remove capability")
	}
}
