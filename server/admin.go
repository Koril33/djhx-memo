package memo

import (
	"bytes"
	"context"
	"crypto/subtle"
	"database/sql"
	"embed"
	"encoding/json"
	"errors"
	"net"
	"net/http"
	"net/mail"
	"net/url"
	"os"
	"regexp"
	"slices"
	"strconv"
	"strings"
	"sync"
	"time"
)

//go:embed admin/*
var adminFiles embed.FS

type adminSession struct {
	generation string
	until      time.Time
}

type adminConsole struct {
	salt        string
	origin      *url.URL
	metricsHash string
	// Serialize browser commands, including publication of a new policy.
	commands sync.Mutex
	sessions map[string]adminSession
}

type adminData map[string]any

const adminCookie = "__Host-MemoAdmin"

var metricTokenPattern = regexp.MustCompile(`^[A-Za-z0-9_-]{32,128}$`)

func (s *Server) initAdmin() error {
	if s.cfg.AdminOrigin == "" && s.cfg.MetricsFile == "" {
		return nil
	}
	a := &adminConsole{sessions: make(map[string]adminSession), salt: randomToken()}
	if origin := s.cfg.AdminOrigin; origin != "" {
		u, err := url.Parse(origin)
		if err != nil || u.User != nil || u.Hostname() == "" || u.Host != strings.ToLower(u.Host) || origin != u.Scheme+"://"+u.Host ||
			(u.Scheme != "https" && (u.Scheme != "http" || net.ParseIP(u.Hostname()) == nil)) || strings.HasSuffix(u.Host, ":") {
			return errors.New("admin origin requires a canonical HTTPS origin or explicit HTTP IP origin")
		}
		if port := u.Port(); port != "" {
			n, e := strconv.Atoi(port)
			if e != nil || n < 1 || n > 65535 || port != strconv.Itoa(n) || n == 80 && u.Scheme == "http" || n == 443 && u.Scheme == "https" {
				return errors.New("admin origin requires a canonical port")
			}
		}
		a.origin = u
	}
	if path := s.cfg.MetricsFile; path != "" {
		stat, err := os.Lstat(path)
		if err != nil || !stat.Mode().IsRegular() || stat.Mode().Perm()&0077 != 0 || stat.Size() > 132 {
			return errors.New("metrics token requires a private regular file")
		}
		raw, err := os.ReadFile(path)
		token := strings.TrimSpace(string(raw))
		if err != nil || !metricTokenPattern.MatchString(token) {
			return errors.New("invalid metrics credential")
		}
		a.metricsHash = hash("Bearer " + token)
	}
	s.admin = a
	s.traffic = newTraffic()
	return nil
}

func (s *Server) serveAdmin(w http.ResponseWriter, r *http.Request) {
	a := s.admin
	h := w.Header()
	h.Set("Referrer-Policy", "no-referrer")
	h.Set("X-Frame-Options", "DENY")
	h.Set("X-Robots-Tag", "noindex, nofollow")
	h.Set("Content-Security-Policy", "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'")
	path := r.URL.Path
	if a == nil || r.URL.EscapedPath() != path || r.URL.RawQuery != "" || r.URL.ForceQuery {
		http.NotFound(w, r)
		return
	}
	if path == "/admin/metrics" {
		s.scrape(w, r)
		return
	}
	if a.origin == nil || r.Host != a.origin.Host || s.secureTransport(r) != (a.origin.Scheme == "https") {
		http.NotFound(w, r)
		return
	}
	if r.Method == http.MethodGet {
		switch path {
		case "/admin":
			http.Redirect(w, r, "/admin/", http.StatusFound)
			return
		case "/admin/":
			path = "/admin/index.html"
		case "/admin/experience.js", "/admin/app.js", "/admin/ui.js", "/admin/views.js", "/admin/styles.css", "/admin/tokens.css", "/admin/mark.svg":
		default:
			http.NotFound(w, r)
			return
		}
		data, err := adminFiles.ReadFile(path[1:])
		if err != nil {
			http.NotFound(w, r)
			return
		}
		switch {
		case strings.HasSuffix(path, ".js"):
			h.Set("Content-Type", "text/javascript; charset=utf-8")
		case strings.HasSuffix(path, ".css"):
			h.Set("Content-Type", "text/css; charset=utf-8")
		case strings.HasSuffix(path, ".svg"):
			h.Set("Content-Type", "image/svg+xml")
		default:
			h.Set("Content-Type", "text/html; charset=utf-8")
		}
		_, _ = w.Write(data)
		return
	}
	if r.Method != http.MethodPost || !strings.HasPrefix(path, "/admin/api/") ||
		len(r.Header.Values("Origin")) != 1 || r.Header.Get("Origin") != a.origin.String() || r.Header.Get("X-Memo-Admin") != "1" ||
		r.Header.Get("Authorization") != "" {
		writeJSON(w, 403, adminData{"error": "origin"})
		return
	}
	cmd := strings.TrimPrefix(path, "/admin/api/")
	var raw json.RawMessage
	var in adminInput
	limit := 8192
	if cmd == "site" {
		limit = 192 << 10
	}
	if readJSON(w, r, limit, &raw) != nil || !adminFields(cmd, raw) || decode(raw, &in) != nil {
		writeJSON(w, 400, adminData{"error": "invalid"})
		return
	}
	ctx, cancel := context.WithTimeout(r.Context(), 8*time.Second)
	defer cancel()
	out, err := s.adminCall(w, r.WithContext(ctx), cmd, in)
	if err == nil {
		writeJSON(w, 200, out)
		return
	}
	status, code := 503, "unavailable"
	switch {
	case errors.Is(err, errDelivery):
		var stage deliveryFailure
		if errors.As(err, &stage) {
			writeJSON(w, http.StatusBadGateway, adminData{"error": "delivery", "stage": stage})
			return
		}
		status, code = 502, "delivery"
	case errors.Is(err, errInput):
		status, code = 400, "invalid"
	case errors.Is(err, errDenied):
		status, code = 403, "denied"
	case errors.Is(err, errSession):
		status, code = 401, "expired"
	case errors.Is(err, errConflict):
		status, code = 409, "changed"
	case errors.Is(err, errLimit):
		status, code = 429, "limited"
	}
	writeJSON(w, status, adminData{"error": code})
}

// An omitted or null pause flag must not reopen access. Match exact keys and
// reject duplicates, including alternate spelling through JSON escapes.
func adminFields(cmd string, raw []byte) bool {
	fields, ok := map[string]string{
		"setup": "code username email password", "login": "username password", "password": "current password",
		"state": "", "bind": "", "logout": "", "overview": "", "diagnose": "", "settings": "policy",
		"users": "query offset", "devices": "query offset", "invites": "query offset", "shares": "query offset", "audit": "query offset",
		"issue": "value", "cancel": "id", "suspend": "user version", "resume": "user version", "quota": "user version value",
		"disconnect": "user id version", "revoke": "user id version", "revokeAll": "version value",
		"inviteHistory": "query offset id", "prune": "value", "forget": "id", "cleanup": "version value",
		"site": "version site", "siteFields": "name intro notice logo help theme mode showLinks showAdmin",
		"notify": "version notify", "notifyFields": "backup offsite mail hook host port tls user secret from recipient endpoint events hookEvents eraseMail eraseHook",
		"mailTest": "version", "hookTest": "version", "verifyMail": "version code",
		"policyFields": "revision name registrationPaused uploadsPaused sharesPaused textOnly quota hours login register backupHours warning",
	}[cmd]
	if !ok {
		return false
	}
	want := strings.Fields(fields)
	d := json.NewDecoder(bytes.NewReader(raw))
	if first, e := d.Token(); e != nil || first != json.Delim('{') {
		return false
	}
	for d.More() {
		key, e := d.Token()
		k, valid := key.(string)
		i := slices.Index(want, k)
		if e != nil || !valid || i < 0 {
			return false
		}
		want = slices.Delete(want, i, i+1)
		var part json.RawMessage
		if d.Decode(&part) != nil || string(part) == "null" || (k == "policy" || k == "site" || k == "notify") && !adminFields(k+"Fields", part) {
			return false
		}
	}
	last, e := d.Token()
	return e == nil && last == json.Delim('}') && len(want) == 0
}

type adminInput struct {
	nextHash string
	Site     *siteConfig     `json:"site"`
	Notify   *channelInput   `json:"notify"`
	Username string          `json:"username"`
	Email    string          `json:"email"`
	Password string          `json:"password"`
	Current  string          `json:"current"`
	Code     string          `json:"code"`
	Policy   *instancePolicy `json:"policy"`
	User     string          `json:"user"`
	ID       string          `json:"id"`
	Version  string          `json:"version"`
	Value    int             `json:"value"`
	Query    string          `json:"query"`
	Offset   int             `json:"offset"`
}

func (s *Server) adminCall(w http.ResponseWriter, r *http.Request, cmd string, in adminInput) (adminData, error) {
	a := s.admin
	ctx := r.Context()
	a.commands.Lock()
	defer a.commands.Unlock()
	if ctx.Err() != nil {
		return nil, ctx.Err()
	}
	keyIP := "admin-auth:" + s.clientIP(r)
	if cmd == "login" || cmd == "setup" || cmd == "password" {
		if limited, retry := s.limited(keyIP, 10, 15*time.Minute, false); limited {
			w.Header().Set("Retry-After", strconv.Itoa(retry))
			return nil, errLimit
		}
	}
	if cmd == "state" {
		var ready bool
		err := s.store.db.QueryRowContext(ctx, "SELECT EXISTS(SELECT 1 FROM instance_admin)").Scan(&ready)
		return adminData{"ready": ready}, err
	}
	if cmd == "login" || cmd == "setup" {
		out, err := s.adminLogin(w, ctx, cmd, in)
		if errors.Is(err, errDenied) || errors.Is(err, errInput) {
			s.limited(keyIP, 10, 15*time.Minute, true)
		}
		return out, err
	}
	token := r.Header.Get("X-Memo-Admin-Session")
	if a.origin.Scheme == "https" {
		cookies := r.CookiesNamed(adminCookie)
		if len(cookies) != 1 {
			return nil, errSession
		}
		token = cookies[0].Value
	}
	key := hash(token)
	session, ok := a.sessions[key]
	if !ok || !s.store.now().Before(session.until) {
		delete(a.sessions, key)
		return nil, errSession
	}
	if a.origin.Scheme == "https" {
		tag := hash("admin-binding:" + s.cfg.Epoch + ":" + token)
		if cmd != "bind" && r.Header.Get("X-Memo-Admin-Binding") != tag {
			return nil, errSession
		}
	}
	if cmd == "logout" {
		// Invalidate only this generation. A late Set-Cookie would log out a later tab.
		delete(a.sessions, key)
		return adminData{}, nil
	}
	if cmd == "password" {
		if !validPassword(in.Password) {
			return nil, errInput
		}
		var phc string
		if err := s.store.db.QueryRowContext(ctx, "SELECT password_hash FROM instance_admin WHERE generation=?", session.generation).Scan(&phc); err != nil {
			return nil, errSession
		}
		if !passwordOK(phc, in.Current) {
			s.limited(keyIP, 10, 15*time.Minute, true)
			return nil, errDenied
		}
		// The transaction below rechecks the generation after both Argon2 calls.
		in.nextHash = passwordHash(in.Password)
	}
	tx, err := s.store.db.BeginTx(ctx, nil)
	if err != nil {
		return nil, err
	}
	defer rollbackIfOpen(tx)
	var name, email string
	err = tx.QueryRowContext(ctx, "SELECT username,email FROM instance_admin WHERE generation=?", session.generation).Scan(&name, &email)
	if errors.Is(err, sql.ErrNoRows) {
		delete(a.sessions, key)
		return nil, errSession
	}
	if err != nil {
		return nil, err
	}
	switch cmd {
	case "bind":
		if a.origin.Scheme != "https" {
			return nil, errSession
		}
		remaining := session.until.Sub(s.store.now())
		if remaining <= 0 {
			return nil, errSession
		}
		return adminData{"binding": hash("admin-binding:" + s.cfg.Epoch + ":" + token), "remainingMs": remaining.Milliseconds()}, nil
	case "overview":
		return s.adminOverview(ctx, tx, name, email)
	case "mailTest", "hookTest", "verifyMail":
		return s.checkChannel(ctx, tx, cmd, in)
	case "users", "devices", "invites", "inviteHistory", "shares", "audit":
		return s.adminList(ctx, tx, cmd, in)
	case "diagnose":
		// Do not hold the serialized writer during a potentially expensive check.
		if err = tx.Rollback(); err != nil {
			return nil, err
		}
		return s.adminDiagnose(ctx)
	}
	return s.adminChange(ctx, tx, cmd, in)
}

func setAdminCookie(w http.ResponseWriter, token string, age int) {
	http.SetCookie(w, &http.Cookie{Name: adminCookie, Value: token, Path: "/", HttpOnly: true, Secure: true, SameSite: http.SameSiteStrictMode, MaxAge: age})
}

func validAdminEmail(address string) bool {
	if len(address) > 254 || strings.IndexFunc(address, func(r rune) bool { return r > 126 || r < 33 }) >= 0 {
		return false
	}
	parsed, err := mail.ParseAddress(address)
	return err == nil && parsed.Address == address && strings.Count(address, "@") == 1
}

func (s *Server) adminLogin(w http.ResponseWriter, ctx context.Context, cmd string, in adminInput) (adminData, error) {
	a := s.admin
	if !validPassword(in.Password) {
		return nil, errDenied
	}
	username := in.Username
	var generation string
	if cmd == "setup" {
		email := in.Email
		if !usernamePattern.MatchString(username) || !validAdminEmail(email) {
			return nil, errInput
		}
		generation = uuid()
		if err := s.createAdmin(ctx, username, email, generation, in); err != nil {
			return nil, err
		}
	} else {
		var phc string
		err := s.store.db.QueryRowContext(ctx, "SELECT password_hash,generation FROM instance_admin WHERE username=? OR email=?", username, username).Scan(&phc, &generation)
		if errors.Is(err, sql.ErrNoRows) {
			phc = s.dummyHash
		} else if err != nil {
			return nil, err
		}
		if !passwordOK(phc, in.Password) || generation == "" {
			return nil, errDenied
		}
		tx, err := s.store.db.BeginTx(ctx, nil)
		if err != nil {
			return nil, err
		}
		defer rollbackIfOpen(tx)
		var current string
		if err = tx.QueryRowContext(ctx, "SELECT generation FROM instance_admin").Scan(&current); err != nil {
			return nil, err
		}
		if current != generation {
			return nil, errDenied
		}
		now := s.store.now()
		for k, v := range a.sessions {
			if !now.Before(v.until) || v.generation != generation {
				delete(a.sessions, k)
			}
		}
		if len(a.sessions) >= 32 {
			return nil, errLimit
		}
		if err = audit(ctx, tx, stamp(s.store.now()), "admin", "login", ""); err != nil {
			return nil, err
		}
		if err = tx.Commit(); err != nil {
			return nil, err
		}
	}
	now := s.store.now()
	out := adminData{}
	token := randomToken()
	duration := 30 * time.Minute
	if a.origin.Scheme == "https" {
		duration = 8 * time.Hour
		setAdminCookie(w, token, int(duration.Seconds()))
		out["binding"] = hash("admin-binding:" + s.cfg.Epoch + ":" + token)
	} else {
		out["session"] = token
	}
	a.sessions[hash(token)] = adminSession{generation, now.Add(duration)}
	out["remainingMs"] = duration.Milliseconds()
	return out, nil
}

func (s *Server) createAdmin(ctx context.Context, username, email, generation string, in adminInput) error {
	phc := passwordHash(in.Password)
	tx, err := s.store.db.BeginTx(ctx, nil)
	if err != nil {
		return err
	}
	defer rollbackIfOpen(tx)
	now := stamp(s.store.now())
	var digest string
	err = tx.QueryRowContext(ctx, "SELECT digest FROM admin_claim WHERE singleton=1 AND epoch=? AND expires_at>? AND NOT EXISTS(SELECT 1 FROM instance_admin)", s.cfg.Epoch, now).Scan(&digest)
	if errors.Is(err, sql.ErrNoRows) {
		return errDenied
	}
	if err != nil {
		return err
	}
	if subtle.ConstantTimeCompare([]byte(hash(in.Code)), []byte(digest)) != 1 {
		return errDenied
	}
	if _, err = tx.ExecContext(ctx, "INSERT INTO instance_admin VALUES(1,?,?,?,?)", username, strings.ToLower(email), phc, generation); err != nil {
		return err
	}
	if _, err = tx.ExecContext(ctx, "DELETE FROM admin_claim"); err != nil {
		return err
	}
	if err = audit(ctx, tx, now, "admin", "setup", ""); err != nil {
		return err
	}
	return tx.Commit()
}
