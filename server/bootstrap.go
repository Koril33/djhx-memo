package memo

import (
	"bytes"
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"net/http"
	"net/url"
	"os"
	"path/filepath"
	"runtime"
	"strconv"
	"strings"
	"sync"
	"time"
)

const (
	bootstrapBytes = 128 << 20
	bootstrapRows  = 25000
	bootstrapTTL   = 15 * time.Minute
	bootstrapTime  = 2 * time.Second
	pageEnvelope   = 512 // Upper bound including manifest, page index and final newline.
)

type bootstrapManifest struct {
	ID    string `json:"snapshot_id"`
	Epoch string `json:"epoch"`
	H     string `json:"snapshot_cursor"`
	Rows  int    `json:"total_rows"`
	Pages int    `json:"total_pages"`
}

type bootstrapJob struct {
	owner    identity
	request  string
	manifest bootstrapManifest
	deadline time.Time
	building bool
	bytes    int
}

func (j *bootstrapJob) owns(a identity) bool {
	return a.UserID == j.owner.UserID && a.DeviceID == j.owner.DeviceID && a.TokenHash == j.owner.TokenHash
}

type bootstrapCache struct {
	mu       sync.Mutex
	root     string
	users    map[string]bool
	jobs     map[string]*bootstrapJob
	building bool
	closed   bool
	stop     chan struct{}
	done     chan struct{}
	readers  chan struct{}
}

func privateBootstrapDir(mode os.FileMode) bool {
	// Production CLI is Unix-only. On Windows direct test embeddings use a
	// fixture directory secured by the current user profile's inherited ACL.
	return runtime.GOOS == "windows" || mode.Perm() == 0700
}

func newBootstrap(s *Server) (*bootstrapCache, error) {
	if s.cfg.BootstrapDir == "" && len(s.cfg.BootstrapUsers) == 0 {
		return nil, nil
	}
	if !filepath.IsAbs(s.cfg.BootstrapDir) || len(s.cfg.BootstrapUsers) == 0 {
		return nil, errors.New("bootstrap requires a private absolute runtime directory and an account allowlist")
	}
	b := &bootstrapCache{root: s.cfg.BootstrapDir, users: map[string]bool{}, jobs: map[string]*bootstrapJob{}, stop: make(chan struct{}), done: make(chan struct{}), readers: make(chan struct{}, 4)}
	for _, user := range s.cfg.BootstrapUsers {
		if !uuidPattern.MatchString(user) {
			return nil, errors.New("invalid bootstrap allowlist")
		}
		b.users[user] = true
	}
	if e := os.Mkdir(b.root, 0700); e != nil && !os.IsExist(e) {
		return nil, errors.New("cannot create private bootstrap directory")
	}
	info, err := os.Lstat(b.root)
	if err != nil || !info.IsDir() || !privateBootstrapDir(info.Mode()) {
		return nil, errors.New("invalid private bootstrap directory")
	}
	// The caller must own this directory exclusively (CLI holds the instance epoch lock).
	// Remove only our job names, never other directories or the configured root.
	entries, err := os.ReadDir(b.root)
	if err != nil {
		return nil, errors.New("cannot list bootstrap directory")
	}
	for _, entry := range entries {
		name := entry.Name()
		if strings.HasPrefix(name, "job-") && uuidPattern.MatchString(strings.TrimPrefix(name, "job-")) {
			if os.RemoveAll(filepath.Join(b.root, name)) != nil {
				return nil, errors.New("cannot clean stale bootstrap jobs")
			}
		}
	}
	go func() {
		defer close(b.done)
		ticker := time.NewTicker(time.Second)
		defer ticker.Stop()
		for {
			select {
			case <-ticker.C:
				b.mu.Lock()
				b.sweep(s.store.now())
				b.mu.Unlock()
			case <-b.stop:
				return
			}
		}
	}()
	return b, nil
}

func (b *bootstrapCache) enabled(a identity) bool {
	if b == nil || !b.users[a.UserID] {
		return false
	}
	b.mu.Lock()
	defer b.mu.Unlock()
	return !b.closed
}

func (b *bootstrapCache) path(id string) string { return filepath.Join(b.root, "job-"+id) }

// Requires mu. Failed deletions keep their reservation and are retried; they are never served.
func (b *bootstrapCache) sweep(now time.Time) {
	for id, job := range b.jobs {
		if !job.building && (b.closed || !now.Before(job.deadline)) {
			if os.RemoveAll(b.path(id)) == nil {
				delete(b.jobs, id)
			}
		}
	}
}

func (b *bootstrapCache) close() {
	b.mu.Lock()
	if !b.closed {
		b.closed = true
		close(b.stop)
	}
	b.sweep(time.Time{})
	b.mu.Unlock()
	<-b.done
}

func (s *Server) bootstrapStart(w http.ResponseWriter, r *http.Request, a identity) error {
	if !s.bootstrap.enabled(a) {
		return apiError("NOT_FOUND")
	}
	if r.URL.RawQuery != "" {
		return apiError("INVALID_REQUEST")
	}
	var raw json.RawMessage
	if e := readJSON(w, r, 512, &raw); e != nil {
		return e
	}
	d := json.NewDecoder(bytes.NewReader(raw))
	start, e := d.Token()
	if e != nil || start != json.Delim('{') {
		return apiError("INVALID_REQUEST")
	}
	fields := map[string]string{}
	for d.More() {
		key, e := d.Token()
		if e != nil || (key != "request_id" && key != "epoch") {
			return apiError("INVALID_REQUEST")
		}
		var value string
		name := key.(string)
		if fields[name] != "" || d.Decode(&value) != nil || !uuidPattern.MatchString(value) {
			return apiError("INVALID_REQUEST")
		}
		fields[name] = value
	}
	if len(fields) != 2 {
		return apiError("INVALID_REQUEST")
	}
	if fields["epoch"] != s.cfg.Epoch {
		return apiError("SYNC_EPOCH_MISMATCH")
	}
	b := s.bootstrap
	now := s.store.now()
	b.mu.Lock()
	b.sweep(now)
	if b.closed {
		b.mu.Unlock()
		return apiError("NOT_FOUND")
	}
	count, used := 0, 0
	sessionJob := false
	for id, j := range b.jobs {
		used += j.bytes
		if j.owner.UserID == a.UserID {
			count++
		}
		if !j.owns(a) {
			continue
		}
		sessionJob = true
		if j.request != fields["request_id"] {
			continue
		}
		if j.building {
			b.mu.Unlock()
			w.Header().Set("Retry-After", "2")
			return apiError("SERVER_BUSY")
		}
		b.mu.Unlock()
		return s.bootstrapSend(w, r, a, id, -1)
	}
	if sessionJob || count >= 2 {
		b.mu.Unlock()
		w.Header().Set("Retry-After", "15")
		return apiError("RATE_LIMITED")
	}
	if b.building || used+bootstrapBytes > 2*bootstrapBytes || len(b.jobs) >= 256 {
		b.mu.Unlock()
		w.Header().Set("Retry-After", "2")
		return apiError("SERVER_BUSY")
	}
	if limited, wait := s.limited("bootstrap:"+a.UserID, 4, time.Minute, true); limited {
		b.mu.Unlock()
		w.Header().Set("Retry-After", strconv.Itoa(wait))
		return apiError("RATE_LIMITED")
	}
	id := uuid()
	job := &bootstrapJob{owner: a, request: fields["request_id"], bytes: bootstrapBytes, building: true}
	b.jobs[id] = job
	b.building = true
	b.mu.Unlock()

	ctx, cancel := context.WithTimeout(r.Context(), bootstrapTime)
	m := bootstrapManifest{ID: id, Epoch: s.cfg.Epoch}
	stored, err := s.store.materializeBootstrap(ctx, a, b.path(id), &m)
	if ctx.Err() != nil {
		err = apiError("SERVER_BUSY")
		w.Header().Set("Retry-After", "2")
	}
	cancel()
	b.mu.Lock()
	b.building, job.building = false, false
	if err != nil || b.closed {
		job.deadline = time.Time{}
		b.sweep(s.store.now())
	} else {
		job.manifest, job.bytes = m, stored
		job.deadline = s.store.now().Add(bootstrapTTL)
	}
	b.mu.Unlock()
	if err != nil {
		return err
	}
	return s.bootstrapSend(w, r, a, id, -1)
}

func (s *Store) materializeBootstrap(ctx context.Context, a identity, dir string, m *bootstrapManifest) (int, error) {
	if e := os.Mkdir(dir, 0700); e != nil {
		return 0, e
	}
	tx, e := s.db.BeginTx(ctx, &sql.TxOptions{ReadOnly: true})
	if e != nil {
		return 0, e
	}
	defer func() { _ = tx.Rollback() }()
	if e = validIdentity(ctx, tx, a, stamp(s.now())); e != nil {
		return 0, e
	}
	var head int64
	if e = tx.QueryRowContext(ctx, "SELECT head_seq FROM user_sync_state WHERE user_id=?", a.UserID).Scan(&head); e != nil {
		return 0, e
	}
	m.H = num(head)
	rows, e := tx.QueryContext(ctx, "SELECT "+noteColumns+" FROM notes WHERE user_id=? ORDER BY id", a.UserID)
	if e != nil {
		return 0, e
	}
	defer func() { _ = rows.Close() }()
	var page bytes.Buffer
	page.WriteByte('[')
	inPage, stored := 0, 0
	flush := func() error {
		page.WriteByte(']')
		stored += page.Len() + pageEnvelope
		if stored > bootstrapBytes {
			return apiError("BOOTSTRAP_TOO_LARGE")
		}
		if e := ctx.Err(); e != nil {
			return e
		}
		if e := os.WriteFile(filepath.Join(dir, strconv.Itoa(m.Pages)), page.Bytes(), 0600); e != nil {
			return e
		}
		m.Pages++
		page.Reset()
		page.WriteByte('[')
		inPage = 0
		return nil
	}
	var maxSeq int64
	for rows.Next() {
		if m.Rows >= bootstrapRows {
			return 0, apiError("BOOTSTRAP_TOO_LARGE")
		}
		n, e := scanNote(rows)
		if e != nil {
			return 0, e
		}
		seq, e := counter(n.Seq)
		if e != nil || seq < 1 || seq > head {
			return 0, errors.New("invalid authoritative snapshot sequence")
		}
		maxSeq = max(maxSeq, seq)
		raw, e := json.Marshal(n)
		if e != nil || len(raw)+pageEnvelope+2 > maxBody {
			return 0, errors.New("invalid authoritative snapshot row")
		}
		if inPage >= 50 || page.Len()+len(raw)+pageEnvelope+2 > maxBody {
			if e = flush(); e != nil {
				return 0, e
			}
		}
		if inPage > 0 {
			page.WriteByte(',')
		}
		page.Write(raw)
		inPage++
		m.Rows++
	}
	if e = rows.Err(); e != nil {
		return 0, e
	}
	if head != maxSeq {
		return 0, errors.New("invalid authoritative snapshot head")
	}
	if inPage > 0 {
		if e = flush(); e != nil {
			return 0, e
		}
	}
	return stored, tx.Commit()
}

func (s *Server) bootstrapGet(w http.ResponseWriter, r *http.Request, a identity) error {
	if !s.bootstrap.enabled(a) {
		return apiError("NOT_FOUND")
	}
	parts := strings.Split(strings.TrimPrefix(r.URL.Path, "/v1/sync/bootstrap/"), "/")
	if len(parts) != 3 || parts[1] != "pages" || !uuidPattern.MatchString(parts[0]) {
		return apiError("NOT_FOUND")
	}
	page, e := counter(parts[2])
	q, qe := url.ParseQuery(r.URL.RawQuery)
	if e != nil || page > 2147483647 || qe != nil || len(q) != 1 || len(q["epoch"]) != 1 || !uuidPattern.MatchString(q.Get("epoch")) {
		return apiError("INVALID_REQUEST")
	}
	if q.Get("epoch") != s.cfg.Epoch {
		return apiError("SYNC_EPOCH_MISMATCH")
	}
	return s.bootstrapSend(w, r, a, parts[0], int(page))
}

func (s *Server) bootstrapSend(w http.ResponseWriter, r *http.Request, a identity, id string, page int) error {
	b := s.bootstrap
	if page >= 0 {
		select {
		case b.readers <- struct{}{}:
			defer func() { <-b.readers }()
		default:
			w.Header().Set("Retry-After", "2")
			return apiError("SERVER_BUSY")
		}
	}
	b.mu.Lock()
	job := b.jobs[id]
	if b.closed || job == nil || !job.owns(a) || job.building {
		b.mu.Unlock()
		return apiError("NOT_FOUND")
	}
	m := job.manifest
	if !s.store.now().Before(job.deadline) {
		b.mu.Unlock()
		return apiError("BOOTSTRAP_EXPIRED")
	}
	var notes json.RawMessage
	if page >= 0 {
		if page >= m.Pages {
			b.mu.Unlock()
			return apiError("NOT_FOUND")
		}
		var err error
		notes, err = os.ReadFile(filepath.Join(b.path(id), strconv.Itoa(page)))
		if err != nil {
			b.mu.Unlock()
			return err
		}
	}
	b.mu.Unlock()
	var payload any = m
	if page >= 0 {
		payload = struct {
			bootstrapManifest
			Page  int             `json:"page"`
			Notes json.RawMessage `json:"notes"`
		}{m, page, notes}
	}
	raw, err := json.Marshal(payload)
	if err != nil || len(raw)+1 > maxBody {
		return errors.New("invalid stored bootstrap page")
	}
	// Finish disk reads and encoding before rechecking the exact session, as a
	// revoke or re-login can overtake either operation. No lock spans network IO.
	if e := validIdentity(r.Context(), s.store.db, a, stamp(s.store.now())); e != nil {
		return e
	}
	b.mu.Lock()
	valid := !b.closed && b.jobs[id] == job && s.store.now().Before(job.deadline)
	b.mu.Unlock()
	if !valid {
		return apiError("NOT_FOUND")
	}
	if page >= 0 {
		_ = http.NewResponseController(w).SetWriteDeadline(time.Now().Add(30 * time.Second))
	}
	w.Header().Set("Content-Type", "application/json; charset=utf-8")
	w.WriteHeader(http.StatusOK)
	_, _ = w.Write(append(raw, '\n'))
	return nil
}
