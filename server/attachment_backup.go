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
	"syscall"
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

// backupAttachmentLab assumes the caller has exclusive access to the database
// and file root. A failed backup must not replace the last complete set.
func backupAttachmentLab(ctx context.Context, store *Store, a *attachmentLab, destination string) (err error) {
	if !store.attachmentLab || a == nil {
		return errors.New("paired attachment backup requires the isolated store")
	}
	// Refuse further file requests while creating the snapshot. The caller
	// must also stop note writers and must not restart this lab instance.
	a.mu.Lock()
	a.closed.Store(true)
	active := a.total + a.publicReads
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
			reportCleanupError(os.RemoveAll(abs))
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
	if err = verifyRootID(a.root, snap.RootID); err != nil {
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

func attachmentArchiveDB(ctx context.Context, dir string) (out attachmentArchive, err error) {
	path := filepath.Join(dir, archiveDB)
	root, err := os.OpenRoot(dir)
	if err != nil {
		return out, err
	}
	defer finishRead(root, &err)
	f, err := privateArchiveInput(root, archiveDB)
	if err != nil {
		return out, err
	}
	h := sha256.New()
	_, err = io.Copy(h, archiveContextReader{ctx, f})
	finishRead(f, &err)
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
	defer finishRead(db, &err)
	var version, latest int
	if err = db.QueryRowContext(ctx, "PRAGMA user_version").Scan(&version); err != nil ||
		version < attachmentSchemaVersion || version > len(migrationNames) {
		return out, errors.New("unsupported attachment archive schema")
	}
	if err = db.QueryRowContext(ctx, "SELECT COALESCE(MAX(version),0) FROM schema_migrations").Scan(&latest); err != nil || latest != version {
		return out, errors.New("attachment archive migration history is inconsistent")
	}
	for i, name := range migrationNames[:version] {
		migration, readErr := migrations.ReadFile(name)
		var checksum string
		if readErr != nil || db.QueryRowContext(ctx, "SELECT checksum FROM schema_migrations WHERE version=?", i+1).Scan(&checksum) != nil || checksum != hash(string(migration)) {
			return out, errors.New("attachment archive migration checksum mismatch")
		}
	}
	var integrity string
	if err = db.QueryRowContext(ctx, "PRAGMA integrity_check").Scan(&integrity); err != nil || integrity != "ok" {
		return out, errors.New("attachment backup database integrity failed")
	}
	var foreignKeyViolation bool
	if err = db.QueryRowContext(ctx, "SELECT EXISTS(SELECT 1 FROM pragma_foreign_key_check)").Scan(&foreignKeyViolation); err != nil || foreignKeyViolation {
		return out, errors.New("attachment backup database foreign key check failed")
	}
	if err = db.QueryRowContext(ctx, "SELECT root_id FROM attachment_storage WHERE singleton=1").Scan(&out.RootID); err != nil || !uuidPattern.MatchString(out.RootID) {
		return out, errors.New("attachment backup has no valid root binding")
	}
	rows, err := db.QueryContext(ctx, "SELECT generation,digest,size,invalid FROM attachment_objects ORDER BY generation")
	if err != nil {
		return out, err
	}
	defer finishRead(rows, &err)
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

func privateArchiveInput(root *os.Root, name string) (*os.File, error) {
	f, err := root.OpenFile(name, os.O_RDONLY|syscall.O_NOFOLLOW|syscall.O_NONBLOCK, 0)
	if err != nil {
		return nil, errors.New("archive file is not readable")
	}
	info, err := f.Stat()
	if err != nil || !info.Mode().IsRegular() || info.Mode().Perm() != 0600 {
		reportCleanupError(f.Close())
		return nil, errors.New("archive input must be a private regular file")
	}
	return f, nil
}

type archiveContextReader struct {
	ctx   context.Context
	input io.Reader
}

func (r archiveContextReader) Read(p []byte) (int, error) {
	if err := r.ctx.Err(); err != nil {
		return 0, err
	}
	return r.input.Read(p)
}

func verifyAttachmentLabBackup(ctx context.Context, dir string) error {
	_, err := inspectAttachmentArchive(ctx, dir)
	return err
}

func openPrivateArchiveDir(path string) (*os.Root, error) {
	info, err := os.Lstat(path)
	if err != nil || !info.IsDir() || info.Mode().Perm() != 0700 {
		return nil, errors.New("archive directory must be private and not a symbolic link")
	}
	return os.OpenRoot(path)
}

func inspectAttachmentArchive(ctx context.Context, dir string) (recorded attachmentArchive, err error) {
	dir, err = filepath.Abs(dir)
	if err != nil {
		return recorded, err
	}
	archive, err := openPrivateArchiveDir(dir)
	if err != nil {
		return recorded, err
	}
	defer finishRead(archive, &err)
	marker, err := privateArchiveInput(archive, archiveManifest)
	if err != nil {
		return recorded, err
	}
	const maxManifest = 8 << 20
	raw, err := io.ReadAll(io.LimitReader(marker, maxManifest+1))
	finishRead(marker, &err)
	if err != nil {
		return recorded, err
	}
	if len(raw) > maxManifest || decode(raw, &recorded) != nil || recorded.Format != 1 {
		return recorded, errors.New("invalid attachment backup completion marker")
	}
	actual, err := attachmentArchiveDB(ctx, dir)
	if err != nil {
		return recorded, err
	}
	if recorded.DatabaseDigest != actual.DatabaseDigest || recorded.RootID != actual.RootID || !slices.Equal(recorded.Objects, actual.Objects) {
		return recorded, errors.New("attachment backup manifest differs from database")
	}
	root, err := openPrivateArchiveDir(filepath.Join(dir, archiveBlobs))
	if err != nil {
		return recorded, err
	}
	defer finishRead(root, &err)
	if err = verifyRootID(root, actual.RootID); err != nil {
		return recorded, err
	}
	a := &attachmentLab{root: root}
	for _, obj := range actual.Objects {
		if err := ctx.Err(); err != nil {
			return recorded, err
		}
		if _, err := a.check(attachmentObject{Digest: obj.Digest, Size: obj.Size, gen: obj.Generation}); err != nil {
			return recorded, errors.New("attachment backup file verification failed")
		}
	}
	// Every required generation has been verified. Reject extra material,
	// including partial files, by bounding the directory walk by the manifest.
	dirFile, err := root.Open(".")
	if err != nil {
		return recorded, err
	}
	defer finishRead(dirFile, &err)
	names, err := dirFile.Readdirnames(len(actual.Objects) + 2)
	if err != nil && !errors.Is(err, io.EOF) {
		return recorded, err
	}
	if len(names) != len(actual.Objects)+1 {
		return recorded, errors.New("attachment backup does not contain the exact published file set")
	}
	return actual, nil
}

func verifyRootID(root *os.Root, expected string) error {
	f, err := privateArchiveInput(root, ".attachment-root")
	if err != nil {
		return err
	}
	data, err := io.ReadAll(io.LimitReader(f, 37))
	finishRead(f, &err)
	if err != nil {
		return err
	}
	if string(data) != expected {
		return errors.New("attachment backup root marker mismatch")
	}
	return nil
}
