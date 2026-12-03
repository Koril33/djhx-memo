package memo

import (
	"crypto/subtle"
	"database/sql"
	"errors"
	"net"
	"net/http"
	"net/url"
	"strings"
	"time"
)

const webPrefix = "/web-api"
const webSessionHeader = "X-Memo-Web-Session"
const webCredentialPrefix = "w1_"

func parseWebOrigin(origin string, development bool) (*url.URL, error) {
	if origin == "" {
		return nil, nil
	}
	u, err := url.Parse(origin)
	if err != nil || u.String() != origin || origin != u.Scheme+"://"+u.Host || u.Hostname() == "" ||
		u.Hostname() != strings.ToLower(u.Hostname()) || strings.HasSuffix(u.Host, ":") || u.User != nil {
		return nil, errors.New("Web origin must be an exact HTTP(S) origin without a path")
	}
	if u.Scheme == "https" && u.Port() != "443" {
		return u, nil
	}
	host := u.Hostname()
	if development && u.Scheme == "http" && u.Port() != "80" && (host == "localhost" || net.ParseIP(host).IsLoopback()) {
		return u, nil
	}
	return nil, errors.New("Web origin requires HTTPS, except explicit loopback HTTP development")
}

func (s *Server) webCookieName() string {
	if s.webOrigin.Scheme == "https" {
		return "__Host-djhx_memo_web"
	}
	return "djhx_memo_web_dev"
}

func (s *Server) webTransportAllowed(r *http.Request) bool {
	if s.webOrigin.Scheme == "http" {
		return s.cfg.DevHTTP && net.ParseIP(s.clientIP(r)).IsLoopback()
	}
	return s.secureTransport(r)
}

type webSession struct {
	UserID          string `json:"user_id"`
	Username        string `json:"username"`
	DeviceID        string `json:"device_id"`
	ExpiresAt       string `json:"expires_at"`
	Epoch           string `json:"epoch"`
	ProtocolVersion int    `json:"protocol_version"`
	Tag             string `json:"session_tag"`
}

func webSessionTag(token, epoch string) string {
	return hash("djhx-memo:web-session:v1:" + epoch + ":" + token)
}

func (s *Server) serveWeb(w http.ResponseWriter, r *http.Request) {
	if s.webOrigin == nil {
		writeError(w, r, apiError("NOT_FOUND"))
		return
	}
	if r.URL.EscapedPath() != r.URL.Path || len(r.Header.Values("Authorization")) != 0 {
		writeError(w, r, apiError("INVALID_REQUEST"))
		return
	}
	origins := r.Header.Values("Origin")
	safe := r.Method == http.MethodGet || r.Method == http.MethodHead
	if !s.webTransportAllowed(r) || !strings.EqualFold(r.Host, s.webOrigin.Host) || len(origins) > 1 ||
		(len(origins) == 1 && origins[0] != s.webOrigin.String()) || (len(origins) == 0 && !safe) ||
		(r.Header.Get("Sec-Fetch-Site") != "" && r.Header.Get("Sec-Fetch-Site") != "same-origin") {
		writeError(w, r, apiError("WEB_ORIGIN_DENIED"))
		return
	}
	path := strings.TrimPrefix(r.URL.Path, webPrefix)
	if (path == "/login" || path == "/register") && r.Method == http.MethodPost {
		s.webAuthorize(w, r, path == "/register")
		return
	}
	cookies := r.CookiesNamed(s.webCookieName())
	if len(cookies) != 1 || len(cookies[0].Value) != len(webCredentialPrefix)+43 || !strings.HasPrefix(cookies[0].Value, webCredentialPrefix) {
		writeError(w, r, apiError("AUTH_REQUIRED"))
		return
	}
	token := cookies[0].Value
	tag := webSessionTag(token, s.cfg.Epoch)
	lookup := path == "/session" && r.Method == http.MethodGet
	if !lookup {
		tags := r.Header.Values(webSessionHeader)
		if len(tags) != 1 || subtle.ConstantTimeCompare([]byte(tags[0]), []byte(tag)) != 1 {
			writeError(w, r, apiError("AUTH_REQUIRED"))
			return
		}
	}
	a, err := s.store.authenticateDevice(r.Context(), token)
	if err != nil {
		writeError(w, r, err)
		return
	}
	switch {
	case lookup:
		s.webCurrentSession(w, r, a, tag)
	case path == "/logout" && r.Method == http.MethodPost:
		if err := s.store.revoke(r.Context(), a, a.DeviceID); err != nil {
			writeError(w, r, err)
			return
		}
		s.stopStreams(a.DeviceID, a.TokenHash)
		// The browser Cookie is inert after revocation. A delayed logout response
		// must not overwrite a replacement Cookie already received in another tab.
		w.WriteHeader(http.StatusNoContent)
	case path == "/notes" && r.Method == http.MethodGet:
		s.webListNotes(w, r, a, token)
	case path == "/notes/set-deleted" && r.Method == http.MethodPost:
		if !webProtocol(w, r) {
			return
		}
		s.pushRequest(w, r, a, true)
	case path == "/export" && r.Method == http.MethodGet:
		if !webProtocol(w, r) {
			return
		}
		s.webExport(w, webForward(r, path, token), a)
	case r.Method == http.MethodGet && strings.HasPrefix(path, "/notes/"):
		s.webGetNote(w, r, a, strings.TrimPrefix(path, "/notes/"))
	case path == "/v1/events" && r.Method == http.MethodGet:
		if webProtocol(w, r) {
			s.eventStream(w, r, a, true)
		}
	case path == "/v1/export" && r.Method == http.MethodGet:
		if webProtocol(w, r) {
			s.exportHTTP(w, webForward(r, path, token), a, true)
		}
	case webNativeRoute(path, r.Method):
		s.serveAuthenticated(w, webForward(r, path, token), a, true)
	default:
		writeError(w, r, apiError("NOT_FOUND"))
	}
}

func webForward(r *http.Request, path, token string) *http.Request {
	forward := r.Clone(r.Context())
	forward.URL.Path = path
	forward.URL.RawPath = ""
	forward.Header.Set("Authorization", "Bearer "+token)
	forward.Header.Del("Cookie")
	forward.Header.Del(webSessionHeader)
	return forward
}

func webProtocol(w http.ResponseWriter, r *http.Request) bool {
	if values := r.Header.Values("X-Memo-Protocol"); len(values) == 1 && values[0] == "2" {
		return true
	}
	writeError(w, r, apiError("PROTOCOL_UNSUPPORTED"))
	return false
}

func webNativeRoute(path, method string) bool {
	switch path {
	case "/v1/devices", "/v1/sync/status", "/v1/shares", attachmentPrefix + "/limits":
		return method == http.MethodGet
	case "/v1/sync/push", "/v1/notes/purge", attachmentPrefix + "/exists":
		return method == http.MethodPost
	}
	if id, ok := strings.CutPrefix(path, "/v1/devices/"); ok {
		if id, record := strings.CutSuffix(id, "/record"); record {
			return method == http.MethodDelete && uuidPattern.MatchString(id)
		}
		return method == http.MethodDelete && uuidPattern.MatchString(id)
	}
	if digest, ok := strings.CutPrefix(path, attachmentPrefix+"/sha256/"); ok {
		return (method == http.MethodGet || method == http.MethodHead || method == http.MethodPut) && attachmentDigest.MatchString(digest)
	}
	if id, ok := strings.CutPrefix(path, "/v1/notes/"); ok {
		if id, ok := strings.CutSuffix(id, "/share"); ok {
			return (method == http.MethodGet || method == http.MethodPost) && uuidPattern.MatchString(id)
		}
	}
	return false
}

func (s *Server) webAuthorize(w http.ResponseWriter, r *http.Request, register bool) {
	if r.URL.RawQuery != "" || r.URL.ForceQuery {
		writeError(w, r, apiError("INVALID_REQUEST"))
		return
	}
	session, ok := s.authorize(w, r, register, true)
	if !ok {
		return
	}
	a := identity{UserID: session.UserID, DeviceID: session.DeviceID, TokenHash: hash(session.Token)}
	if err := validIdentity(r.Context(), s.store.db, a, stamp(s.store.now())); err != nil {
		writeError(w, r, err)
		return
	}
	expires, err := time.Parse(time.RFC3339, session.ExpiresAt)
	if err != nil {
		writeError(w, r, apiError("INTERNAL_ERROR"))
		return
	}
	path := webPrefix
	if s.webOrigin.Scheme == "https" {
		path = "/" // __Host- requires the root path and forbids Domain.
	}
	http.SetCookie(w, &http.Cookie{
		Name: s.webCookieName(), Value: session.Token, Path: path, Expires: expires,
		HttpOnly: true, Secure: s.webOrigin.Scheme == "https", SameSite: http.SameSiteStrictMode,
	})
	status := http.StatusOK
	if register {
		status = http.StatusCreated
	}
	writeJSON(w, status, webSession{
		UserID: session.UserID, Username: session.Username, DeviceID: session.DeviceID, ExpiresAt: session.ExpiresAt,
		Epoch: session.Epoch, ProtocolVersion: session.ProtocolVersion, Tag: webSessionTag(session.Token, session.Epoch),
	})
}

func (s *Server) webCurrentSession(w http.ResponseWriter, r *http.Request, a identity, tag string) {
	if r.URL.RawQuery != "" || r.URL.ForceQuery {
		writeError(w, r, apiError("INVALID_REQUEST"))
		return
	}
	session := webSession{UserID: a.UserID, DeviceID: a.DeviceID, Epoch: s.cfg.Epoch, ProtocolVersion: 2, Tag: tag}
	err := s.store.db.QueryRowContext(r.Context(), `SELECT u.username,d.expires_at FROM devices d
JOIN users u ON u.id=d.user_id WHERE d.user_id=? AND d.id=? AND d.token_hash=? AND d.revoked_at IS NULL
AND d.expires_at>?`, a.UserID, a.DeviceID, a.TokenHash, stamp(s.store.now())).Scan(&session.Username, &session.ExpiresAt)
	if errors.Is(err, sql.ErrNoRows) {
		err = apiError("AUTH_REQUIRED")
	}
	if err != nil {
		writeError(w, r, err)
		return
	}
	writeJSON(w, http.StatusOK, session)
}
