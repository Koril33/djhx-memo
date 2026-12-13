package memo

import (
	"bytes"
	"context"
	"crypto/sha256"
	"database/sql"
	"encoding/hex"
	"encoding/json"
	"errors"
	"io"
	"net"
	"net/http"
	"os"
	"regexp"
	"strconv"
	"strings"
	"time"
)

const attachmentPrefix = "/v1/attachments"
const attachmentEpochHeader = "X-Memo-Epoch"

var attachmentDigest = regexp.MustCompile(`^[0-9a-f]{64}$`)

func attachmentPath(path string) bool {
	return path == attachmentPrefix || strings.HasPrefix(path, attachmentPrefix+"/")
}

func (s *Server) attachmentHTTP(w http.ResponseWriter, r *http.Request, owner identity) error {
	a := s.attachments
	if !a.enabled(owner) {
		return apiError("NOT_FOUND")
	}
	if r.URL.EscapedPath() != r.URL.Path || r.URL.RawQuery != "" || r.URL.ForceQuery {
		return apiError("INVALID_REQUEST")
	}
	if err := s.validateAttachmentHeaders(r); err != nil {
		return err
	}
	if !a.slot(owner.UserID) {
		w.Header().Set("Retry-After", "1")
		return apiError("RATE_LIMITED")
	}
	defer a.releaseSlot(owner.UserID)
	return s.routeAttachment(w, r, owner)
}

func (s *Server) validateAttachmentHeaders(r *http.Request) error {
	if len(r.Header.Values("Authorization")) != 1 {
		return apiError("INVALID_REQUEST")
	}
	if values := r.Header.Values("X-Memo-Protocol"); len(values) != 1 || values[0] != "2" {
		return apiError("PROTOCOL_UNSUPPORTED")
	}
	epoch := r.Header.Values(attachmentEpochHeader)
	if len(epoch) != 1 || !uuidPattern.MatchString(epoch[0]) {
		return apiError("INVALID_REQUEST")
	}
	if epoch[0] != s.cfg.Epoch {
		return apiError("SYNC_EPOCH_MISMATCH")
	}
	return nil
}

func (s *Server) routeAttachment(w http.ResponseWriter, r *http.Request, owner identity) error {
	a := s.attachments
	ctl := http.NewResponseController(w)
	if err := ctl.SetWriteDeadline(time.Now().Add(75 * time.Second)); err != nil {
		return apiError("SERVER_BUSY")
	}
	switch {
	case r.URL.Path == attachmentPrefix+"/limits" && r.Method == http.MethodGet:
		return s.attachmentLimits(w, r, owner)
	case r.URL.Path == attachmentPrefix+"/exists" && r.Method == http.MethodPost:
		return s.attachmentExists(w, r, owner)
	case r.URL.Path == attachmentPrefix+"/gc" && r.Method == http.MethodPost:
		return apiError("ATTACHMENT_GC_DISABLED")
	}
	digest, ok := strings.CutPrefix(r.URL.Path, attachmentPrefix+"/sha256/")
	if !ok || !attachmentDigest.MatchString(digest) {
		return apiError("NOT_FOUND")
	}
	switch r.Method {
	case http.MethodPut:
		if a.paused || s.policy.Load().UploadsPaused {
			return apiError("ATTACHMENTS_DISABLED")
		}
		if limited, retry := s.limited("attachment-put:"+owner.UserID, 30, time.Minute, true); limited {
			w.Header().Set("Retry-After", strconv.Itoa(retry))
			return apiError("RATE_LIMITED")
		}
		if err := ctl.SetReadDeadline(time.Now().Add(60 * time.Second)); err != nil {
			return apiError("SERVER_BUSY")
		}
		return s.attachmentPut(w, r, owner, digest)
	case http.MethodGet, http.MethodHead:
		for _, name := range []string{"If-Match", "If-None-Match", "If-Modified-Since", "If-Unmodified-Since"} {
			if len(r.Header.Values(name)) != 0 {
				return apiError("INVALID_REQUEST")
			}
		}
		return s.attachmentGet(w, r, owner, digest)
	default:
		return apiError("NOT_FOUND")
	}
}

func (s *Server) attachmentLimits(w http.ResponseWriter, r *http.Request, owner identity) error {
	ctx := r.Context()
	quota, paused, err := s.uploadPolicy(ctx, s.store.db, owner.UserID)
	if err != nil {
		return err
	}
	var used int64
	if err := s.store.db.QueryRowContext(ctx, "SELECT COALESCE(sum(size),0) FROM attachment_objects WHERE user_id=? AND invalid=0", owner.UserID).Scan(&used); err != nil {
		return err
	}
	if err := validIdentity(ctx, s.store.db, owner, stamp(s.store.now())); err != nil {
		return err
	}
	w.Header().Set(attachmentEpochHeader, s.cfg.Epoch)
	writeJSON(w, http.StatusOK, map[string]any{
		"uploads_enabled": !paused, "gc_enabled": false, "max_file_bytes": attachmentMaxBytes,
		"quota_bytes": quota, "stored_bytes": used, "max_long_edge": attachmentMaxEdge,
		"max_pixels": attachmentMaxEdge * attachmentMaxEdge, "allowed_mime": []string{"image/jpeg", "image/png"}, "grace_seconds": 604800,
	})
	return nil
}

func (s *Server) attachmentGet(w http.ResponseWriter, r *http.Request, owner identity, digest string) error {
	ctx := r.Context()
	m, err := attachmentMetadata(ctx, s.store.db, owner.UserID, digest)
	if errors.Is(err, sql.ErrNoRows) {
		return apiError("NOT_FOUND")
	}
	if err != nil {
		return err
	}
	var raw []byte
	if r.Method == http.MethodHead {
		f, e := s.attachments.open(m)
		err = e
		if f != nil {
			err = f.Close()
		}
	} else {
		raw, err = s.attachments.check(m)
	}
	if errors.Is(err, errAttachmentUnavailable) {
		if !m.bad {
			if err = s.markAttachmentInvalid(ctx, owner, m); err != nil {
				return err
			}
		}
		return apiError("NOT_FOUND")
	}
	if err != nil {
		return apiError("SERVER_BUSY")
	}
	if err = validIdentity(ctx, s.store.db, owner, stamp(s.store.now())); err != nil {
		return err
	}
	w.Header().Set(attachmentEpochHeader, s.cfg.Epoch)
	w.Header().Set("Content-Type", m.MIME)
	w.Header().Set("Content-Length", num(m.Size))
	w.Header().Set("X-Attachment-Width", strconv.FormatUint(uint64(m.Width), 10))
	w.Header().Set("X-Attachment-Height", strconv.FormatUint(uint64(m.Height), 10))
	w.WriteHeader(http.StatusOK)
	if r.Method == http.MethodGet {
		_, _ = w.Write(raw)
	}
	return nil
}

func (s *Server) markAttachmentInvalid(ctx context.Context, owner identity, m attachmentObject) error {
	tx, err := s.store.db.BeginTx(ctx, nil)
	if err != nil {
		return err
	}
	defer rollbackIfOpen(tx)
	if err = validIdentity(ctx, tx, owner, stamp(s.store.now())); err != nil {
		return err
	}
	if _, err = tx.ExecContext(ctx, "UPDATE attachment_objects SET invalid=1 WHERE user_id=? AND digest=? AND generation=?", owner.UserID, m.Digest, m.gen); err != nil {
		return err
	}
	return tx.Commit()
}

func (s *Server) attachmentExists(w http.ResponseWriter, r *http.Request, owner identity) error {
	var body json.RawMessage
	if err := readJSON(w, r, 64<<10, &body); err != nil {
		return err
	}
	// Only one exact field is allowed. Decoder.Token detects a duplicate
	// instead of accepting last-value-wins JSON into a Go struct or map.
	d := json.NewDecoder(bytes.NewReader(body))
	start, _ := d.Token()
	key, _ := d.Token()
	var digests []string
	if start != json.Delim('{') || key != "digests" || d.Decode(&digests) != nil || digests == nil || len(digests) > 500 || d.More() {
		return apiError("INVALID_REQUEST")
	}
	seen := make(map[string]struct{}, len(digests))
	for _, digest := range digests {
		if _, duplicate := seen[digest]; duplicate || !attachmentDigest.MatchString(digest) {
			return apiError("INVALID_REQUEST")
		}
		seen[digest] = struct{}{}
	}
	objects, err := s.attachmentCandidates(r.Context(), owner.UserID, digests)
	if err != nil {
		return err
	}
	matches := make([]string, 0, len(objects))
	for _, digest := range digests {
		m, ok := objects[digest]
		if !ok {
			continue
		}
		f, err := s.attachments.open(m)
		if errors.Is(err, errAttachmentUnavailable) {
			continue
		}
		if err != nil || f.Close() != nil {
			return apiError("SERVER_BUSY")
		}
		matches = append(matches, digest)
	}
	if err := validIdentity(r.Context(), s.store.db, owner, stamp(s.store.now())); err != nil {
		return err
	}
	w.Header().Set(attachmentEpochHeader, s.cfg.Epoch)
	writeJSON(w, http.StatusOK, map[string][]string{"exists": matches})
	return nil
}

// Gather metadata in one bounded statement and release the only SQLite
// connection before checking files. HTTP preserves the caller's input order.
func (s *Server) attachmentCandidates(ctx context.Context, user string, digests []string) (out map[string]attachmentObject, err error) {
	out = make(map[string]attachmentObject)
	if len(digests) == 0 {
		return out, nil
	}
	args := make([]any, 1, len(digests)+1)
	args[0] = user
	for _, digest := range digests {
		args = append(args, digest)
	}
	query := "SELECT digest,generation,size FROM attachment_objects WHERE user_id=? AND invalid=0 AND digest IN (?" + strings.Repeat(",?", len(digests)-1) + ")"
	rows, err := s.store.db.QueryContext(ctx, query, args...)
	if err != nil {
		return nil, err
	}
	defer finishRead(rows, &err)
	for rows.Next() {
		var m attachmentObject
		if err = rows.Scan(&m.Digest, &m.gen, &m.Size); err != nil {
			return nil, err
		}
		out[m.Digest] = m
	}
	return out, rows.Err()
}

func (s *Server) attachmentPut(w http.ResponseWriter, r *http.Request, owner identity, digest string) error {
	if len(r.TransferEncoding) != 0 || len(r.Header.Values("Content-Encoding")) != 0 {
		return apiError("ATTACHMENT_UNSUPPORTED_MEDIA_TYPE")
	}
	if len(r.Header.Values("Content-Length")) != 1 || r.ContentLength < 0 {
		return apiError("ATTACHMENT_LENGTH_REQUIRED")
	}
	if r.ContentLength == 0 {
		return apiError("INVALID_REQUEST")
	}
	if r.ContentLength > attachmentMaxBytes {
		return apiError("ATTACHMENT_TOO_LARGE")
	}
	kinds := r.Header.Values("Content-Type")
	if len(kinds) != 1 || (kinds[0] != "image/jpeg" && kinds[0] != "image/png") {
		return apiError("ATTACHMENT_UNSUPPORTED_MEDIA_TYPE")
	}
	a := s.attachments
	if !a.reserve(r.ContentLength) {
		return apiError("ATTACHMENT_STORAGE_FULL")
	}
	m := attachmentObject{Digest: digest, MIME: kinds[0], Size: r.ContentLength, gen: uuid()}
	stage, final := "stage-"+m.gen, "blob-"+m.gen
	staged, linked, keep := false, false, false
	defer func() {
		retained := 0
		if staged && !removeOrMissing(a.root, stage) {
			retained++
		}
		if linked && (keep || !removeOrMissing(a.root, final)) {
			retained++
		}
		n := int64(0)
		if retained == 0 {
			n = m.Size
		}
		a.release(n, 2-retained)
	}()
	f, err := a.root.OpenFile(stage, os.O_RDWR|os.O_CREATE|os.O_EXCL, 0600)
	if err != nil {
		return apiError("ATTACHMENT_STORAGE_FULL")
	}
	staged = true
	if err = prepareAttachment(f, http.MaxBytesReader(w, r.Body, m.Size), &m); err != nil {
		return err
	}
	if err = a.root.Link(stage, final); err != nil {
		return apiError("ATTACHMENT_STORAGE_FULL")
	}
	linked = true
	if err = a.syncDir(); err != nil {
		return apiError("ATTACHMENT_STORAGE_FULL")
	}
	if s.store.failpoint != nil {
		if err = s.store.failpoint("attachment_before_publish"); err != nil {
			return err
		}
	}
	var status int
	status, keep, err = s.publishAttachment(r.Context(), owner, m)
	if err != nil {
		return err
	}
	w.Header().Set(attachmentEpochHeader, s.cfg.Epoch)
	writeJSON(w, status, m)
	return nil
}

type attachmentStage interface {
	io.ReadWriteSeeker
	io.Closer
	Sync() error
}

// A delayed storage error can surface on Close even after Sync. Finish the
// staging handle before creating any link or recording a published generation.
func prepareAttachment(f attachmentStage, stream io.Reader, m *attachmentObject) (err error) {
	defer func() {
		if closeErr := f.Close(); closeErr != nil {
			if err == nil {
				err = apiError("ATTACHMENT_STORAGE_FULL")
			} else {
				reportCleanupError(closeErr)
			}
		}
	}()
	h := sha256.New()
	if err = copyAttachmentBody(stream, io.MultiWriter(f, h), m.Size); err != nil {
		return err
	}
	if hex.EncodeToString(h.Sum(nil)) != m.Digest {
		return apiError("ATTACHMENT_DIGEST_MISMATCH")
	}
	if _, err = f.Seek(0, io.SeekStart); err != nil {
		return apiError("ATTACHMENT_STORAGE_FULL")
	}
	raw := make([]byte, m.Size)
	if _, err = io.ReadFull(f, raw); err != nil {
		return apiError("SERVER_BUSY")
	}
	var extra [1]byte
	if n, readErr := f.Read(extra[:]); n != 0 || readErr != io.EOF {
		return apiError("SERVER_BUSY")
	}
	// A mismatched readback after a valid upload is a server storage failure.
	stored := sha256.Sum256(raw)
	if hex.EncodeToString(stored[:]) != m.Digest {
		return apiError("SERVER_BUSY")
	}
	dim, err := validateAttachmentImage(raw, m.MIME)
	if errors.Is(err, errAttachmentMediaType) {
		return apiError("ATTACHMENT_UNSUPPORTED_MEDIA_TYPE")
	}
	if err != nil {
		return apiError("ATTACHMENT_INVALID_IMAGE")
	}
	m.Width, m.Height = dim.width, dim.height
	if err = f.Sync(); err != nil {
		return apiError("ATTACHMENT_STORAGE_FULL")
	}
	return nil
}

func removeOrMissing(root *os.Root, name string) bool {
	err := root.Remove(name)
	return err == nil || errors.Is(err, os.ErrNotExist)
}

func copyAttachmentBody(r io.Reader, w io.Writer, length int64) error {
	var copied int64
	buf := make([]byte, 32<<10)
	for {
		n, readErr := r.Read(buf)
		if n > 0 {
			if int64(n) > length-copied {
				return apiError("INVALID_REQUEST")
			}
			if num, err := w.Write(buf[:n]); err != nil || num != n {
				return apiError("ATTACHMENT_STORAGE_FULL")
			}
			copied += int64(n)
		}
		if readErr == nil {
			continue
		}
		if readErr == io.EOF && copied == length {
			return nil
		}
		var timed net.Error
		if errors.As(readErr, &timed) && timed.Timeout() {
			return apiError("ATTACHMENT_UPLOAD_TIMEOUT")
		}
		return apiError("INVALID_REQUEST")
	}
}

// An observation is just for an immutable file generation. Verify bytes
// without SQLite, then transact and retry if another publisher replaced it.
func (s *Server) publishAttachment(ctx context.Context, owner identity, m attachmentObject) (int, bool, error) {
	for i := 0; i < 3; i++ {
		old, err := attachmentMetadata(ctx, s.store.db, owner.UserID, m.Digest)
		if err != nil && !errors.Is(err, sql.ErrNoRows) {
			return 0, false, err
		}
		oldReadable := false
		if err == nil {
			_, err = s.attachments.check(old)
			if err != nil && !errors.Is(err, errAttachmentUnavailable) {
				return 0, false, apiError("SERVER_BUSY")
			}
			oldReadable = err == nil
		}
		status, keep, again, err := s.commitAttachment(ctx, owner, m, old, oldReadable)
		if !again {
			return status, keep, err
		}
	}
	return 0, false, apiError("SERVER_BUSY")
}

func (s *Server) commitAttachment(ctx context.Context, owner identity, m, observed attachmentObject, oldReadable bool) (status int, keep, again bool, err error) {
	tx, err := s.store.db.BeginTx(ctx, nil)
	if err != nil {
		return 0, false, false, err
	}
	defer rollbackIfOpen(tx)
	if err = validIdentity(ctx, tx, owner, stamp(s.store.now())); err != nil {
		return 0, false, false, err
	}
	quota, paused, err := s.uploadPolicy(ctx, tx, owner.UserID)
	if err != nil {
		return 0, false, false, err
	}
	if !s.attachments.enabled(owner) || paused {
		return 0, false, false, apiError("ATTACHMENTS_DISABLED")
	}
	current, err := attachmentMetadata(ctx, tx, owner.UserID, m.Digest)
	if err != nil && !errors.Is(err, sql.ErrNoRows) {
		return 0, false, false, err
	}
	if current.gen != observed.gen || current.bad != observed.bad {
		return 0, false, true, nil
	}
	if oldReadable {
		if current.MIME != m.MIME || current.Size != m.Size || current.Width != m.Width || current.Height != m.Height {
			return 0, false, false, apiError("INVALID_REQUEST")
		}
		return http.StatusOK, false, false, tx.Commit()
	}
	var userBytes, totalBytes int64
	if err = tx.QueryRowContext(ctx, "SELECT COALESCE(sum(CASE WHEN user_id=? THEN size ELSE 0 END),0), COALESCE(sum(size),0) FROM attachment_objects WHERE invalid=0", owner.UserID).Scan(&userBytes, &totalBytes); err != nil {
		return 0, false, false, err
	}
	delta := m.Size
	if current.gen != "" && !current.bad {
		delta -= current.Size
	}
	if userBytes+delta > quota || totalBytes+delta > attachmentGlobalQuota {
		return 0, false, false, apiError("ATTACHMENT_QUOTA_EXCEEDED")
	}
	if _, err = tx.ExecContext(ctx, `INSERT INTO attachment_objects(user_id,digest,generation,mime,size,width,height,published_at)
VALUES(?,?,?,?,?,?,?,?) ON CONFLICT(user_id,digest) DO UPDATE SET generation=excluded.generation, mime=excluded.mime,
size=excluded.size, width=excluded.width, height=excluded.height, published_at=excluded.published_at, invalid=0`,
		owner.UserID, m.Digest, m.gen, m.MIME, m.Size, m.Width, m.Height, stamp(s.store.now())); err != nil {
		return 0, false, false, err
	}
	// Once COMMIT is attempted, retain the new file even on an ambiguous
	// failure. Never unlink bytes that a recovered transaction may publish.
	return http.StatusCreated, true, false, tx.Commit()
}
