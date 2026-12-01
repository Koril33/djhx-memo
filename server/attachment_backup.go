package memo

import (
	"context"
	"crypto/sha256"
	"database/sql"
	"encoding/hex"
	"encoding/json"
	"errors"
	"io"
	"net/url"
	"os"
	"path/filepath"
	"slices"
	"strings"
)

const (
	archiveDB       = "memo.sqlite"
	archiveBlobs    = "blobs"
	archiveManifest = "complete.json"
)

type archivedAttachment struct {
	Generation string `json:"generation"`
	Digest     string `json:"sha256"`
	Size       int64  `json:"size"`
}

type attachmentArchive struct {
	Format         int                  `json:"format_version"`
	DatabaseDigest string               `json:"database_sha256"`
	RootID         string               `json:"root_id"`
	Objects        []archivedAttachment `json:"objects"`
}

// backupAttachmentLab is only used with an isolated listener already drained
// and every other DB/blob writer stopped. No CLI wires this into production.
// A failed or interrupted backup must not replace the last complete set.
func backupAttachmentLab(ctx context.Context, store *Store, a *attachmentLab, destination string) (err error) {
	if !store.attachmentLab || a == nil {
		return errors.New("paired attachment backup requires the isolated store")
	}
	// Refuse further file requests while creating the snapshot. The caller
	// must also stop note writers and must not restart this lab instance.
	a.mu.Lock()
	a.closed.Store(true)
	active := a.total
	a.mu.Unlock()
	if active != 0 {
		return errors.New("attachment requests still running")
	}
	abs, err := filepath.Abs(destination)
	if err != nil {
		return err
	}
	current, err := filepath.EvalSymlinks(a.root.Name())
	if err != nil {
		return err
	}
	parent, err := filepath.EvalSymlinks(filepath.Dir(abs))
	if err != nil {
		return err
	}
	abs = filepath.Join(parent, filepath.Base(abs))
	rel, err := filepath.Rel(current, abs)
	if err != nil || (rel != ".." && !strings.HasPrefix(rel, ".."+string(os.PathSeparator))) {
		return errors.New("backup destination must be outside the active attachment root")
	}
	if err = os.Mkdir(abs, 0700); err != nil {
		return err
	}
	complete := false
	defer func() {
		if !complete {
			_ = os.RemoveAll(abs)
		}
	}()
	if err = store.backupSQLite(ctx, filepath.Join(abs, archiveDB)); err != nil {
		return err
	}
	snap, err := attachmentArchiveDB(ctx, abs)
	if err != nil {
		return err
	}
	b := filepath.Join(abs, archiveBlobs)
	if err = os.Mkdir(b, 0700); err != nil {
		return err
	}
	if err = durableArchiveFile(filepath.Join(b, ".attachment-root"), []byte(snap.RootID)); err != nil {
		return err
	}
	for _, object := range snap.Objects {
		if err = ctx.Err(); err != nil {
			return err
		}
		raw, readErr := a.check(attachmentObject{Digest: object.Digest, Size: object.Size, gen: object.Generation})
		if readErr != nil {
			return errors.New("published attachment missing or unreadable; backup not complete")
		}
		if err = durableArchiveFile(filepath.Join(b, "blob-"+object.Generation), raw); err != nil {
			return err
		}
	}
	if err = syncArchivePath(b); err != nil {
		return err
	}
	if err = syncArchivePath(filepath.Join(abs, archiveDB)); err != nil {
		return err
	}
	// Write the completion marker only after the DB and its exact file set
	// are durable. Verification always rechecks both, including the marker.
	raw, err := json.Marshal(snap)
	if err != nil {
		return err
	}
	if err = durableArchiveFile(filepath.Join(abs, archiveManifest), raw); err != nil {
		return err
	}
	for _, dir := range []string{abs, parent} {
		if err = syncArchivePath(dir); err != nil {
			return err
		}
	}
	complete = true
	return nil
}

func durableArchiveFile(name string, body []byte) error {
	f, err := os.OpenFile(name, os.O_WRONLY|os.O_CREATE|os.O_EXCL, 0600)
	if err != nil {
		return err
	}
	_, err = f.Write(body)
	if err == nil {
		err = f.Sync()
	}
	return errors.Join(err, f.Close())
}

func syncArchivePath(name string) error {
	f, err := os.Open(name)
	if err != nil {
		return err
	}
	return errors.Join(f.Sync(), f.Close())
}

func attachmentArchiveDB(ctx context.Context, dir string) (attachmentArchive, error) {
	var out attachmentArchive
	path := filepath.Join(dir, archiveDB)
	f, err := os.Open(path)
	if err != nil {
		return out, err
	}
	h := sha256.New()
	_, err = io.Copy(h, f)
	f.Close()
	if err != nil {
		return out, err
	}
	out.DatabaseDigest = hex.EncodeToString(h.Sum(nil))
	out.Format = 1
	out.Objects = []archivedAttachment{}
	// Do not run migrations or generate WAL files inside an immutable archive.
	dsn := (&url.URL{Scheme: "file", Path: path, RawQuery: "mode=ro&immutable=1"}).String()
	db, err := sql.Open("sqlite", dsn)
	if err != nil {
		return out, err
	}
	defer db.Close()
	var integrity string
	if err = db.QueryRowContext(ctx, "PRAGMA integrity_check").Scan(&integrity); err != nil || integrity != "ok" {
		return out, errors.New("attachment backup database integrity failed")
	}
	if err = db.QueryRowContext(ctx, "SELECT root_id FROM attachment_storage WHERE singleton=1").Scan(&out.RootID); err != nil || !uuidPattern.MatchString(out.RootID) {
		return out, errors.New("attachment backup has no valid root binding")
	}
	rows, err := db.QueryContext(ctx, "SELECT generation,digest,size,invalid FROM attachment_objects ORDER BY generation")
	if err != nil {
		return out, err
	}
	defer rows.Close()
	for rows.Next() {
		var m archivedAttachment
		var invalid bool
		if err = rows.Scan(&m.Generation, &m.Digest, &m.Size, &invalid); err != nil {
			return out, err
		}
		if invalid || !uuidPattern.MatchString(m.Generation) || !attachmentDigest.MatchString(m.Digest) || m.Size < 1 || m.Size > attachmentMaxBytes || len(out.Objects) >= attachmentFileBudget {
			return out, errors.New("attachment backup contains missing or invalid published object")
		}
		out.Objects = append(out.Objects, m)
	}
	return out, rows.Err()
}

func verifyAttachmentLabBackup(ctx context.Context, dir string) error {
	dir, err := filepath.Abs(dir)
	if err != nil {
		return err
	}
	marker, err := os.Open(filepath.Join(dir, archiveManifest))
	if err != nil {
		return err
	}
	const maxManifest = 8 << 20
	raw, err := io.ReadAll(io.LimitReader(marker, maxManifest+1))
	marker.Close()
	var recorded attachmentArchive
	if err != nil || len(raw) > maxManifest || decode(raw, &recorded) != nil || recorded.Format != 1 {
		return errors.New("invalid attachment backup completion marker")
	}
	actual, err := attachmentArchiveDB(ctx, dir)
	if err != nil {
		return err
	}
	if recorded.DatabaseDigest != actual.DatabaseDigest || recorded.RootID != actual.RootID || !slices.Equal(recorded.Objects, actual.Objects) {
		return errors.New("attachment backup manifest differs from database")
	}
	root, err := os.OpenRoot(filepath.Join(dir, archiveBlobs))
	if err != nil {
		return err
	}
	defer root.Close()
	f, err := root.Open(".attachment-root")
	if err != nil {
		return err
	}
	data, err := io.ReadAll(io.LimitReader(f, 37))
	f.Close()
	if err != nil || string(data) != actual.RootID {
		return errors.New("attachment backup root marker mismatch")
	}
	a := &attachmentLab{root: root}
	for _, obj := range actual.Objects {
		if err := ctx.Err(); err != nil {
			return err
		}
		if _, err := a.check(attachmentObject{Digest: obj.Digest, Size: obj.Size, gen: obj.Generation}); err != nil {
			return errors.New("attachment backup file verification failed")
		}
	}
	return nil
}
