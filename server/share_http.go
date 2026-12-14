package memo

import (
	"bytes"
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"net/http"
	"net/url"
	"regexp"
	"strings"
	"sync"
	"time"
)

const shareCapability = "note_share_v1"

var sharePath = regexp.MustCompile(`^/s/([0-9A-Za-z]{12})(?:/i/([0-9a-f]{32}))?$`)

type shareService struct {
	base     string
	users    map[string]bool
	mu       sync.Mutex
	buckets  map[string]shareBucket
	inFlight chan struct{}
	render   chan struct{}
	images   chan struct{}
}

type shareBucket struct {
	tokens float64
	last   time.Time
}

func newShareService(base string, users []string) (*shareService, error) {
	if base == "" {
		if len(users) > 0 {
			return nil, errors.New("sharing requires an HTTPS public origin")
		}
		return nil, nil
	}
	u, err := url.Parse(base)
	if err != nil || u.Scheme != "https" || u.Hostname() == "" || u.User != nil ||
		u.RawQuery != "" || u.ForceQuery || strings.Contains(base, "#") ||
		(u.EscapedPath() != "" && u.EscapedPath() != "/") || len(u.Host) > 260 {
		return nil, errors.New("invalid HTTPS public share origin")
	}
	service := &shareService{
		base: "https://" + u.Host, users: make(map[string]bool), buckets: make(map[string]shareBucket),
		inFlight: make(chan struct{}, 16), render: make(chan struct{}, 4), images: make(chan struct{}, 4),
	}
	for _, user := range users {
		if !uuidPattern.MatchString(user) {
			return nil, errors.New("invalid sharing pilot account ID")
		}
		service.users[user] = true
	}
	return service, nil
}

func (a *shareService) enabled(user string) bool {
	return a != nil && (len(a.users) == 0 || a.users[user])
}

func (a *shareService) take(key string, rate, burst float64) bool {
	return a.takeUnits(key, rate, burst, 1)
}
func (a *shareService) takeUnits(key string, rate, burst, cost float64) bool {
	now := time.Now()
	a.mu.Lock()
	defer a.mu.Unlock()
	entry, exists := a.buckets[key]
	if !exists {
		if len(a.buckets) >= 4096 {
			for k, item := range a.buckets {
				if now.Sub(item.last) >= time.Minute {
					delete(a.buckets, k)
				}
			}
			if len(a.buckets) >= 4096 {
				return false
			}
		}
		entry = shareBucket{tokens: burst, last: now}
	}
	entry.tokens = min(burst, entry.tokens+now.Sub(entry.last).Seconds()*rate)
	entry.last = now
	allowed := entry.tokens >= cost
	if allowed {
		entry.tokens -= cost
	}
	a.buckets[key] = entry
	return allowed
}

func (op *shareWrite) UnmarshalJSON(raw []byte) error {
	d := json.NewDecoder(bytes.NewReader(raw))
	tok, err := d.Token()
	if err != nil || tok != json.Delim('{') {
		return apiError("INVALID_REQUEST")
	}
	fields := make(map[string]json.RawMessage)
	for d.More() {
		key, err := d.Token()
		if err != nil {
			return apiError("INVALID_REQUEST")
		}
		name, ok := key.(string)
		if !ok || fields[name] != nil {
			return apiError("INVALID_REQUEST")
		}
		var input json.RawMessage
		if d.Decode(&input) != nil || bytes.Equal(input, []byte("null")) {
			return apiError("INVALID_REQUEST")
		}
		fields[name] = input
	}
	if _, err = d.Token(); err != nil {
		return apiError("INVALID_REQUEST")
	}
	if json.Unmarshal(fields["action"], &op.Action) != nil ||
		json.Unmarshal(fields["request_id"], &op.ID) != nil ||
		json.Unmarshal(fields["expected_version"], &op.Version) != nil || !uuidPattern.MatchString(op.ID) {
		return apiError("INVALID_REQUEST")
	}
	if _, err := counter(op.Version); err != nil {
		return err
	}
	switch op.Action {
	case "revoke":
		if len(fields) != 3 {
			return apiError("INVALID_REQUEST")
		}
	case "create", "rotate":
		if json.Unmarshal(fields["expected_note_rev"], &op.NoteRev) != nil {
			return apiError("INVALID_REQUEST")
		}
		if rev, err := counter(op.NoteRev); err != nil || rev == 0 {
			return apiError("INVALID_REQUEST")
		}
		op.TTL = shareLifetime
		if ttl := fields["expires_in"]; ttl != nil {
			if len(fields) != 5 || json.Unmarshal(ttl, &op.TTL) != nil {
				return apiError("INVALID_REQUEST")
			}
		} else if len(fields) != 4 {
			return apiError("INVALID_REQUEST")
		}
		if op.TTL != 86400 && op.TTL != shareLifetime && op.TTL != 2592000 {
			return apiError("INVALID_REQUEST")
		}
	default:
		return apiError("INVALID_REQUEST")
	}
	return nil
}

func shareAPIRoute(path string) bool {
	return path == "/v1/shares" || (strings.HasPrefix(path, "/v1/notes/") && strings.HasSuffix(path, "/share"))
}

func (s *Server) shareHTTP(w http.ResponseWriter, r *http.Request, a identity) error {
	if !s.shares.enabled(a.UserID) {
		return apiError("NOT_FOUND")
	}
	if r.Header.Get("X-Memo-Protocol") != "2" {
		return apiError("PROTOCOL_UNSUPPORTED")
	}
	epochs := r.Header.Values("X-Memo-Epoch")
	if len(epochs) != 1 || !uuidPattern.MatchString(epochs[0]) || r.URL.RawQuery != "" || r.URL.ForceQuery {
		return apiError("INVALID_REQUEST")
	}
	epoch := epochs[0]
	if epoch != s.cfg.Epoch {
		return apiError("SYNC_EPOCH_MISMATCH")
	}

	ctx, cancel := context.WithTimeout(r.Context(), 5*time.Second)
	defer cancel()
	var body any
	var err error
	path := r.URL.EscapedPath()
	if path == "/v1/shares" && r.Method == http.MethodGet {
		var rows []shareState
		rows, err = s.store.shareList(ctx, a, epoch, s.shares.base)
		body = map[string]any{"shares": rows}
	} else {
		id := strings.TrimSuffix(strings.TrimPrefix(path, "/v1/notes/"), "/share")
		if !uuidPattern.MatchString(id) {
			return apiError("INVALID_REQUEST")
		}
		switch r.Method {
		case http.MethodGet:
			body, err = s.store.shareRead(ctx, a, id, epoch, s.shares.base)
		case http.MethodPost:
			if !s.shares.take("write:"+a.UserID, 10.0/60.0, 5) {
				w.Header().Set("Retry-After", "6")
				return apiError("RATE_LIMITED")
			}
			var op shareWrite
			if err = readJSON(w, r, 2048, &op); err == nil {
				if s.policy.Load().SharesPaused && op.Action != "revoke" {
					return apiError("NOT_FOUND")
				}
				body, err = s.store.shareApply(ctx, a, id, epoch, s.shares.base, op)
			}
		default:
			return apiError("NOT_FOUND")
		}
	}
	if err == nil {
		err = validIdentity(ctx, s.store.db, a, stamp(s.store.now()))
	}
	if ctx.Err() != nil || isBusyShare(err) {
		err = apiError("SERVER_BUSY")
	}
	if err != nil {
		if internal(err).Code == "SERVER_BUSY" {
			w.Header().Set("Retry-After", "2")
		}
		return err
	}
	writeJSON(w, 200, body)
	return nil
}

func isBusyShare(err error) bool {
	var sqliteErr interface{ Code() int }
	return errors.As(err, &sqliteErr) && (sqliteErr.Code()&255 == 5 || sqliteErr.Code()&255 == 6)
}

func (s *Server) publicShare(w http.ResponseWriter, r *http.Request) {
	h := w.Header()
	h.Set("Content-Type", "text/html; charset=utf-8")
	h.Set("Referrer-Policy", "no-referrer")
	h.Set("X-Robots-Tag", "noindex, nofollow, noarchive")
	h.Set("Content-Security-Policy", shareCSP)
	lang := publicPageLanguage(r.Header.Get("Accept-Language"))
	h.Set("Content-Language", lang)
	fail := func(code int) {
		switch code {
		case 429:
			h.Set("Retry-After", "1")
		case 503:
			h.Set("Retry-After", "2")
		}
		w.WriteHeader(code)
		if r.Method != http.MethodHead {
			_, _ = w.Write(publicErrorPage(lang, code))
		}
	}
	if !s.secure(r) || s.shares == nil || s.policy.Load().SharesPaused {
		fail(http.StatusNotFound)
		return
	}
	a := s.shares
	if !a.take("public:all", 50, 100) || !a.take("public:ip:"+s.clientIP(r), 5, 20) {
		fail(http.StatusTooManyRequests)
		return
	}
	match := sharePath.FindStringSubmatch(r.URL.EscapedPath())
	if match == nil || r.URL.RawQuery != "" || r.URL.ForceQuery {
		fail(http.StatusNotFound)
		return
	}
	if r.Method != http.MethodGet && r.Method != http.MethodHead {
		h.Set("Allow", "GET, HEAD")
		fail(http.StatusMethodNotAllowed)
		return
	}
	select {
	case a.inFlight <- struct{}{}:
		defer func() { <-a.inFlight }()
	default:
		fail(http.StatusServiceUnavailable)
		return
	}
	ctx, cancel := context.WithTimeout(r.Context(), 2*time.Second)
	defer cancel()
	if match[2] != "" {
		s.publicImage(ctx, w, r, match[1], match[2], fail)
		return
	}
	user, source, err := s.store.sharedContent(ctx, match[1], s.cfg.Epoch, r.Method == http.MethodHead)
	if errors.Is(err, sql.ErrNoRows) || err == nil && !a.enabled(user) {
		fail(http.StatusNotFound)
		return
	}
	if err != nil {
		fail(http.StatusServiceUnavailable)
		return
	}
	if r.Method == http.MethodHead {
		w.WriteHeader(http.StatusOK)
		return
	}
	select {
	case a.render <- struct{}{}:
	default:
		fail(http.StatusServiceUnavailable)
		return
	}
	finished := make(chan []byte, 1)
	go func() {
		defer func() {
			if recover() != nil {
				finished <- nil
			}
			<-a.render
		}()
		paths := map[string]string{}
		if !s.cfg.ShareTextOnly && !s.policy.Load().TextOnly && s.attachments != nil && s.attachments.enabled(identity{UserID: user}) && !shareComplexityExceeded(source) {
			images, e := s.publishedShareImages(ctx, match[1], user, source)
			if e != nil {
				finished <- nil
				return
			}
			for d, m := range images {
				paths[d] = shareImagePath(match[1], m.gen)
			}
		}
		finished <- publicSharePage(source, lang, paths)
	}()
	select {
	case page := <-finished:
		if page == nil || ctx.Err() != nil {
			fail(http.StatusServiceUnavailable)
			return
		}
		// Keep slow visitors from holding application slots indefinitely.
		_ = http.NewResponseController(w).SetWriteDeadline(time.Now().Add(5 * time.Second))
		defer func() { _ = http.NewResponseController(w).SetWriteDeadline(time.Time{}) }()
		_, _ = w.Write(page)
	case <-ctx.Done():
		fail(http.StatusServiceUnavailable)
	}
}

func (s *Store) sharedContent(ctx context.Context, token, epoch string, head bool) (user, source string, err error) {
	conn, err := s.db.Conn(ctx)
	if err != nil {
		return "", "", err
	}
	defer func() { _ = conn.Close() }()
	err = conn.QueryRowContext(ctx, `SELECT s.user_id,CASE WHEN ? THEN '' ELSE n.content END
        FROM note_share_states s JOIN notes n ON n.user_id=s.user_id AND n.id=s.note_id
        WHERE s.token=? AND s.epoch=? AND s.expires_at>? AND n.deleted=0 AND n.purged=0`,
		head, token, epoch, stamp(s.now())).Scan(&user, &source)
	return
}
