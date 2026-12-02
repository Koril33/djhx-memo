package memo

import (
	"bytes"
	"path/filepath"
	"testing"
)

func TestExplicitAccountScopes(t *testing.T) {
	one, other := uuid(), uuid()
	for _, invalid := range [][]string{nil, {""}, {"*"}, {one, "all"}, {"all", one}, {"ALL"}, {" all"}} {
		if _, err := parseAccountScope(invalid); err == nil {
			t.Fatal("invalid scope accepted")
		}
	}
	list, err := parseAccountScope([]string{one})
	if err != nil || !list.permits(one) || list.permits(other) {
		t.Fatal("explicit list expanded")
	}
	all, err := parseAccountScope([]string{"all"})
	if err != nil || !all.permits(other) || all.permits("") {
		t.Fatal("invalid all-account behavior")
	}
}

func TestAllAccountScopeIncludesRegistrationsWithoutSharingObjects(t *testing.T) {
	store, cfg, existing, _, _, _, _ := labStore(t)
	cfg.AttachmentsDir = filepath.Join(t.TempDir(), "objects")
	cfg.AttachmentsUsers = []string{"all"}
	cfg.AttachmentsUploadsEnabled = true
	cfg.BootstrapDir = filepath.Join(t.TempDir(), "jobs")
	cfg.BootstrapUsers = []string{"all"}
	env := attachEnv(t, store, cfg)
	newUser := env.account(t, "image-new-after-start")
	for _, user := range []Session{existing, newUser} {
		code, body, _ := env.request("GET", "/v1/sync/status", user.Token, nil)
		if code != 200 || !bytes.Contains(body, []byte("attachments_v1")) || !bytes.Contains(body, []byte("bootstrap_snapshot_v1")) {
			t.Fatal("missing advertised feature")
		}
	}
	png, _ := attachmentExamples(t)
	path, _ := imagePath(png)
	assertImageStatus(t, env.imageRequest("PUT", path, newUser.Token, cfg.Epoch, "image/png", png), 201)
	assertImageStatus(t, env.imageRequest("GET", path, newUser.Token, cfg.Epoch, "", nil), 200)
	assertImageStatus(t, env.imageRequest("GET", path, existing.Token, cfg.Epoch, "", nil), 404)
	assertImageStatus(t, env.imageRequest("GET", path, "", cfg.Epoch, "", nil), 401)
}
