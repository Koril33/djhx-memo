package memo

import (
	"bytes"
	"context"
	"os"
	"os/exec"
	"path/filepath"
	"testing"
)

func TestAttachmentOfflineAdminBackupVerifyRestore(t *testing.T) {
	ctx := context.Background()
	s, cfg, owner, _, _, _, dbPath := labStore(t)
	state := t.TempDir()
	blobs := filepath.Join(state, "blobs")
	epoch := filepath.Join(state, "epoch")
	lock, err := LockEpoch(epoch)
	if err != nil {
		t.Fatal(err)
	}
	oldEpoch, err := RotateEpoch(epoch)
	if err != nil {
		t.Fatal(err)
	}
	cfg.Epoch = oldEpoch
	cfg.attachmentLab = &attachmentLabConfig{dir: blobs, users: []string{owner.UserID}}
	env := attachEnv(t, s, cfg)
	png, _ := attachmentExamples(t)
	path, digest := imagePath(png)
	assertImageStatus(t, env.imageRequest("PUT", path, owner.Token, oldEpoch, "image/png", png), 201)
	body := "![offline restore](djhx:attachment/sha256/" + digest + ")"
	env.push(t, owner, Operation{OpID: uuid(), NoteID: uuid(), BaseRev: "0", Content: body})
	backup := filepath.Join(state, "backup")
	if err = BackupAttachmentsOffline(ctx, dbPath, epoch, blobs, backup); err == nil {
		t.Fatal("offline backup ignored service epoch lock")
	}
	if err = lock.Close(); err != nil {
		t.Fatal(err)
	}
	if err = BackupAttachmentsOffline(ctx, dbPath, epoch, blobs, backup); err == nil {
		t.Fatal("offline backup ignored attachment root lock")
	}
	env.http.Close()
	if err = env.api.Shutdown(ctx); err != nil {
		t.Fatal(err)
	}
	if err = s.Close(); err != nil {
		t.Fatal(err)
	}
	if err = BackupAttachmentsOffline(ctx, dbPath, epoch, blobs, backup); err != nil {
		t.Fatal(err)
	}
	if err = VerifyAttachmentBackup(ctx, backup); err != nil {
		t.Fatal(err)
	}
	if binary := os.Getenv("DJHX_ATTACHMENT_ADMIN_TEST_BIN"); binary != "" {
		encryptedAdminDrill(t, binary, dbPath, epoch, blobs, state)
	}

	older := filepath.Join(state, "version-two.sqlite")
	baseline, _, _ := newSchemaTwoFixture(t, older)
	if err = baseline.Close(); err != nil {
		t.Fatal(err)
	}
	if err = BackupAttachmentsOffline(ctx, older, epoch, blobs, filepath.Join(state, "invalid")); err == nil {
		t.Fatal("backup silently migrated a version two database")
	}
	verified, err := OpenForMaintenance(older)
	if err != nil {
		t.Fatal("schema 2 no longer opens after rejected backup")
	}
	var version int
	if err := verified.db.QueryRow("PRAGMA user_version").Scan(&version); err != nil || version != 2 {
		t.Fatalf("rejected backup changed the schema: %d %v", version, err)
	}
	_ = verified.Close()

	aborted, cancel := context.WithCancel(ctx)
	cancel()
	destination := filepath.Join(state, "restored")
	if err = RestoreAttachmentsOffline(aborted, backup, destination); err == nil {
		t.Fatal("canceled restore was accepted")
	}
	if _, err = os.Stat(destination); !os.IsNotExist(err) {
		t.Fatal("canceled restore left a usable destination")
	}
	if err = RestoreAttachmentsOffline(ctx, backup, destination); err != nil {
		t.Fatal(err)
	}
	if err = RestoreAttachmentsOffline(ctx, backup, destination); err == nil {
		t.Fatal("offline restore overwrote an existing destination")
	}
	if _, err = os.Stat(filepath.Join(destination, "restore.ready")); err != nil {
		t.Fatal(err)
	}
	cfg.Epoch, err = LoadEpoch(filepath.Join(destination, "runtime", "epoch"), true)
	if err != nil || cfg.Epoch == oldEpoch {
		t.Fatal("restore did not leave an independent recovery epoch")
	}
	newDB, err := openStore(filepath.Join(destination, archiveDB), true)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = newDB.Close() })
	cfg.attachmentLab = &attachmentLabConfig{dir: filepath.Join(destination, archiveBlobs), users: []string{owner.UserID}, paused: true}
	app := attachEnv(t, newDB, cfg)
	assertImageStatus(t, app.imageRequest("GET", path, owner.Token, oldEpoch, "", nil), 409)
	image := app.imageRequest("GET", path, owner.Token, cfg.Epoch, "", nil)
	assertImageStatus(t, image, 200)
	status, raw, _ := app.request("GET", "/v1/sync/pull?cursor=0&epoch="+cfg.Epoch, owner.Token, nil)
	if status != 200 || !bytes.Contains(raw, []byte(body)) || !bytes.Equal(image.body, png) {
		t.Fatal("recovery drill disagrees with original note and blob")
	}
	if err = durableArchiveFile(filepath.Join(backup, archiveBlobs, "extraneous"), []byte("extra")); err != nil {
		t.Fatal(err)
	}
	if err = VerifyAttachmentBackup(ctx, backup); err == nil {
		t.Fatal("verification accepted an extra unpinned generation")
	}
}

func encryptedAdminDrill(t *testing.T, binary, database, epoch, blobs, work string) {
	t.Helper()
	if !filepath.IsAbs(binary) {
		t.Fatal("test binary must be absolute")
	}
	run := func(program string, args ...string) {
		t.Helper()
		cmd := exec.Command(program, args...)
		if err := cmd.Run(); err != nil {
			t.Fatalf("isolated %s step failed: %v", filepath.Base(program), err)
		}
	}
	archive := filepath.Join(work, "cli-backup")
	run(binary, "attachments-backup", "--db", database, "--epoch-file", epoch, "--attachments-dir", blobs, "--output", archive)
	backupTar := filepath.Join(work, "backup.tar")
	run("tar", "-cf", backupTar, "-C", work, "cli-backup")
	// Disposable recipient stands in for the trusted off-host operator. The
	// production private key and the actual pull destination are never used.
	receiver := t.TempDir()
	keyPath := filepath.Join(receiver, "private.pem")
	cert := filepath.Join(receiver, "recipient.pem")
	run("openssl", "req", "-x509", "-newkey", "rsa:3072", "-nodes", "-days", "1", "-subj", "/CN=Djhx Attachment Lab Recipient", "-keyout", keyPath, "-out", cert)
	cipher := filepath.Join(work, "copy.cms")
	run("openssl", "cms", "-encrypt", "-aes-256-gcm", "-binary", "-outform", "DER", "-in", backupTar, "-out", cipher, "-recip", cert,
		"-keyopt", "rsa_padding_mode:oaep", "-keyopt", "rsa_oaep_md:sha256")
	fetched := filepath.Join(receiver, "fetched.cms")
	run("cp", "--", cipher, fetched)
	recoveredTar := filepath.Join(receiver, "recovered.tar")
	run("openssl", "cms", "-decrypt", "-binary", "-inform", "DER", "-in", fetched, "-out", recoveredTar, "-recip", cert, "-inkey", keyPath)
	run("tar", "-xf", recoveredTar, "-C", receiver)
	fetchedArchive := filepath.Join(receiver, "cli-backup")
	run(binary, "attachments-verify", "--archive", fetchedArchive)
	restored := filepath.Join(receiver, "restored")
	run(binary, "attachments-restore", "--archive", fetchedArchive, "--output", restored)
	if _, err := os.Stat(filepath.Join(restored, "restore.ready")); err != nil {
		t.Fatal("encrypted recovery did not leave a completed restore")
	}
	raw, err := os.ReadFile(fetched)
	if err != nil || len(raw) < 256 {
		t.Fatal("invalid synthetic encrypted transfer")
	}
	raw[len(raw)/2] ^= 1
	tampered := filepath.Join(receiver, "tampered.cms")
	if err = os.WriteFile(tampered, raw, 0600); err != nil {
		t.Fatal(err)
	}
	if exec.Command("openssl", "cms", "-decrypt", "-binary", "-inform", "DER", "-in", tampered, "-out", os.DevNull, "-recip", cert, "-inkey", keyPath).Run() == nil {
		t.Fatal("encrypted transfer tampering was not rejected")
	}
	t.Log("CLI lifecycle: encrypted paired archive transfer, verification, restore and tamper rejection")
}
