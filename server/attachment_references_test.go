package memo

import (
	"archive/zip"
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestAttachmentExportAndFormalReadOnlyEnablement(t *testing.T) {
	s, cfg, owner, other, _, _, _ := labStore(t)
	root := filepath.Join(t.TempDir(), "objects")
	cfg.DevHTTP = false
	cfg.TrustedProxies = []string{"127.0.0.1/32"}
	cfg.AttachmentsDir = root
	cfg.AttachmentsUsers = []string{owner.UserID}
	cfg.AttachmentsUploadsEnabled = true
	env := attachEnv(t, s, cfg)
	png, _ := attachmentExamples(t)
	imagePath, digest := imagePath(png)
	forwarded := [2]string{"X-Forwarded-Proto", "https"}
	request := func(method, path string, who Session, raw []byte) *http.Response {
		t.Helper()
		req, err := http.NewRequest(method, env.http.URL+path, bytes.NewReader(raw))
		if err != nil {
			t.Fatal(err)
		}
		req.Header.Set("Authorization", "Bearer "+who.Token)
		req.Header.Set("X-Memo-Protocol", "2")
		req.Header.Set("X-Memo-Epoch", cfg.Epoch)
		req.Header.Set(forwarded[0], forwarded[1])
		if raw != nil {
			req.Header.Set("Content-Type", "image/png")
		}
		response, err := env.http.Client().Do(req)
		if err != nil {
			t.Fatal(err)
		}
		return response
	}
	check := func(method, path string, who Session, raw []byte, status int) []byte {
		t.Helper()
		response := request(method, path, who, raw)
		defer checkClose(t, response.Body)
		data, err := io.ReadAll(response.Body)
		if err != nil || response.StatusCode != status {
			t.Fatalf("wanted %d, got %d (%v)", status, response.StatusCode, err)
		}
		return data
	}
	check("PUT", imagePath, owner, png, 201)
	a := env.identity(t, owner)
	id, trash := uuid(), uuid()
	body := "![active][p]\n\n[plain][p]\n\n[p]: djhx:attachment/sha256/" + digest
	absent := strings.Repeat("0", 64)
	for _, op := range []Operation{
		{uuid(), id, "0", body, false},
		{uuid(), trash, "0", "![](djhx:attachment/sha256/" + absent + ")", true},
	} {
		if _, _, err := s.push(context.Background(), a, op); err != nil {
			t.Fatal(err)
		}
	}
	path := "/v1/export?attachments=complete"
	files := archiveEntries(t, check("GET", path, owner, nil, 200))
	want := "attachments/" + digest + ".png"
	if !bytes.Equal(files[want], png) || !strings.Contains(string(files[id+".md"]), "![active]("+want+")") ||
		!strings.Contains(string(files[id+".md"]), "[plain][p]\n\n[p]: djhx:") || files[trash+".md"] != nil {
		t.Fatal("bad complete account archive")
	}
	check("GET", path+"&include_deleted=true", owner, nil, 409)
	check("GET", path, other, nil, 404)
	files = archiveEntries(t, check("GET", "/v1/export?attachments=text&include_deleted=true", owner, nil, 200))
	var manifest attachmentExportManifest
	if err := json.Unmarshal(files["manifest.json"], &manifest); err != nil || manifest.FormatVersion != 2 ||
		len(manifest.Missing) != 1 || manifest.Missing[0].Digest != "sha256:"+absent ||
		len(manifest.Omitted) != 1 || manifest.Omitted[0].Digest != "sha256:"+digest ||
		files[want] != nil || !bytes.Equal(files[id+".md"], []byte(body)) {
		t.Fatal("bad text-only attachment manifest")
	}
	env.http.Close()
	if err := env.api.Shutdown(context.Background()); err != nil {
		t.Fatal(err)
	}
	cfg.AttachmentsUploadsEnabled = false
	env = attachEnv(t, s, cfg)
	check("PUT", imagePath, owner, png, 503)
	check("GET", imagePath, owner, nil, 200)
	check("GET", path, owner, nil, 200)
}

func archiveEntries(t *testing.T, raw []byte) map[string][]byte {
	t.Helper()
	z, err := zip.NewReader(bytes.NewReader(raw), int64(len(raw)))
	if err != nil {
		t.Fatal(err)
	}
	result := map[string][]byte{}
	for _, f := range z.File {
		entry, err := f.Open()
		if err != nil {
			t.Fatal(err)
		}
		result[f.Name], err = io.ReadAll(entry)
		checkClose(t, entry)
		if err != nil {
			t.Fatal(err)
		}
	}
	return result
}

func TestSharedAttachmentReferenceLocations(t *testing.T) {
	raw, err := os.ReadFile(filepath.Join("..", "spec", "conformance", "attachment-references.json"))
	if err != nil {
		t.Fatal(err)
	}
	var fixture struct {
		Digest string
		Cases  []struct {
			ID, Markdown string
			Occurrences  int
		}
	}
	if err = json.Unmarshal(raw, &fixture); err != nil {
		t.Fatal(err)
	}
	for _, tc := range fixture.Cases {
		t.Run(tc.ID, func(t *testing.T) {
			body := strings.ReplaceAll(tc.Markdown, "%s", fixture.Digest)
			parsed := parseAttachmentReferences(body)
			if !parsed.complete || len(parsed.images) != tc.Occurrences {
				t.Fatalf("image count %d complete %v", len(parsed.images), parsed.complete)
			}
			var rewritten strings.Builder
			err := rewriteAttachmentMarkdown(&rewritten, body, parsed.images, map[string]string{fixture.Digest: "attachments/blob.png"})
			if err != nil || strings.Count(rewritten.String(), "(attachments/blob.png") != tc.Occurrences {
				t.Fatalf("image rewrite failed: %v", err)
			}
			if tc.ID == "reference-and-link" && !strings.Contains(rewritten.String(), "[保留][p]\r\n\r\n[p]: djhx:attachment/") {
				t.Fatal("rewrote an ordinary link or its definition")
			}
		})
	}
}

func TestAuthoritativeAttachmentRefsPreserveTrashAndRollback(t *testing.T) {
	env := setup(t)
	s := env.store
	ctx := context.Background()
	a := env.identity(t, env.account(t, "index-owner"))
	b := env.identity(t, env.account(t, "index-other"))
	digest := strings.Repeat("a", 64)
	body := "![](djhx:attachment/sha256/" + digest + ")"
	note := uuid()
	push := func(who identity, id, rev, text string, trash bool) {
		t.Helper()
		if _, _, err := s.push(ctx, who, Operation{uuid(), id, rev, text, trash}); err != nil {
			t.Fatal(err)
		}
	}
	check := func(who identity, want int) {
		t.Helper()
		var got int
		if err := s.db.QueryRow("SELECT count(*) FROM attachment_note_refs WHERE user_id=? AND digest=?", who.UserID, digest).Scan(&got); err != nil || got != want {
			t.Fatalf("expected %d references, got %d (%v)", want, got, err)
		}
	}
	push(a, note, "0", body, false)
	push(b, note, "0", "plain", false)
	check(a, 1)
	check(b, 0)
	push(a, note, "1", body, true)
	check(a, 1)
	s.failpoint = func(at string) error {
		if at == "after_note" {
			return errors.New("synthetic rollback")
		}
		return nil
	}
	if _, _, err := s.purge(ctx, a, PurgeRequest{env.epoch, uuid(), note, "2"}); err == nil {
		t.Fatal("missing rollback")
	}
	check(a, 1)
	s.failpoint = nil
	if _, _, err := s.purge(ctx, a, PurgeRequest{env.epoch, uuid(), note, "2"}); err != nil {
		t.Fatal(err)
	}
	check(a, 0)
	push(a, uuid(), "0", body, false)
	if _, err := s.db.Exec("DELETE FROM attachment_note_index"); err != nil {
		t.Fatal(err)
	}
	if indexed, incomplete, err := s.RebuildAttachmentReferences(ctx); err != nil || indexed != 2 || incomplete != 0 {
		t.Fatalf("bad reference rebuild: %d %d %v", indexed, incomplete, err)
	}
	check(a, 1)
	check(b, 0)
}
