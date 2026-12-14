package memo

import (
	"bytes"
	"embed"
	"encoding/base64"
	"html/template"
	"image"
	_ "image/jpeg"
	_ "image/png"
	"net/http"
	"net/url"
	"strings"
)

//go:embed site/*
var siteFiles embed.FS
var landing = template.Must(template.ParseFS(siteFiles, "site/index.html"))

type siteConfig struct {
	Name      string `json:"name"`
	Intro     string `json:"intro"`
	Notice    string `json:"notice"`
	Logo      string `json:"logo"`
	Help      string `json:"help"`
	Theme     string `json:"theme"`
	Mode      string `json:"mode"`
	ShowLinks bool   `json:"showLinks"`
	ShowAdmin bool   `json:"showAdmin"`
}

func siteDefaults() siteConfig {
	return siteConfig{Theme: "auto", Mode: "welcome", ShowLinks: true, ShowAdmin: true}
}

func (p siteConfig) valid() bool {
	if len([]rune(p.Name)) > 64 || len([]rune(p.Intro)) > 180 || len([]rune(p.Notice)) > 1000 || len(p.Help) > 1024 {
		return false
	}
	if p.Mode != "welcome" && p.Mode != "web" && p.Mode != "external" || p.Theme != "auto" && p.Theme != "dark" && p.Theme != "light" {
		return false
	}
	if p.Help != "" {
		u, err := url.Parse(p.Help)
		if err != nil || u.Scheme != "https" || u.User != nil || u.Hostname() == "" {
			return false
		}
	}
	if p.Logo != "" {
		buf, err := base64.StdEncoding.DecodeString(p.Logo)
		if err != nil || len(buf) > 128<<10 {
			return false
		}
		cfg, format, err := image.DecodeConfig(bytes.NewReader(buf))
		if err != nil || format != "png" && format != "jpeg" || cfg.Width > 1024 || cfg.Height > 1024 {
			return false
		}
		_, _, err = image.Decode(bytes.NewReader(buf))
		return err == nil
	}
	return true
}

// Only the bound origin may advertise its own endpoints. No host fallback,
// forwarded host inference or round trips to the official instance.
func (s *Server) serveSite(w http.ResponseWriter, r *http.Request) bool {
	path := r.URL.Path
	if (path != "/" && !strings.HasPrefix(path, "/instance/")) || r.Method != "GET" && r.Method != "HEAD" || r.URL.EscapedPath() != path {
		return false
	}
	matches := func(u *url.URL) bool {
		return u != nil && r.Host == u.Host && s.secureTransport(r) == (u.Scheme == "https")
	}
	admin := s.admin != nil && matches(s.admin.origin)
	web := matches(s.webOrigin)
	if !admin && !web {
		return false
	}
	origin := s.cfg.WebOrigin
	if admin {
		origin = s.cfg.AdminOrigin
	}
	h := w.Header()
	h.Set("Content-Security-Policy", "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'")
	h.Set("Referrer-Policy", "no-referrer")
	h.Set("X-Frame-Options", "DENY")
	h.Set("X-Robots-Tag", "noindex")
	asset := func(data []byte, mime string) bool {
		h.Set("Content-Type", mime)
		if r.Method == "GET" {
			_, _ = w.Write(data)
		}
		return true
	}
	var buf []byte
	switch path {
	case "/instance/site.css", "/instance/site.js":
		buf, _ = siteFiles.ReadFile("site/" + strings.TrimPrefix(path, "/instance/"))
		if strings.HasSuffix(path, ".css") {
			return asset(buf, "text/css; charset=utf-8")
		}
		return asset(buf, "text/javascript; charset=utf-8")
	case "/instance/tokens.css":
		buf, _ = adminFiles.ReadFile("admin/tokens.css")
		return asset(buf, "text/css; charset=utf-8")
	case "/", "/instance/logo", "/instance/brand.json":
	default:
		http.NotFound(w, r)
		return true
	}
	cfg := siteDefaults()
	if _, err := readPreference(r.Context(), s.store.db, "site", &cfg); err != nil {
		http.Error(w, "Unavailable", http.StatusServiceUnavailable)
		return true
	}
	if path == "/instance/brand.json" {
		writeJSON(w, http.StatusOK, adminData{"name": cfg.Name, "logo": cfg.Logo != ""})
		return true
	}
	if cfg.Mode == "external" && path == "/" {
		http.NotFound(w, r)
		return true
	}
	if path == "/instance/logo" {
		if cfg.Logo != "" {
			buf, _ = base64.StdEncoding.DecodeString(cfg.Logo)
			mime := http.DetectContentType(buf)
			if mime == "image/png" || mime == "image/jpeg" {
				return asset(buf, mime)
			}
		}
		buf, _ = adminFiles.ReadFile("admin/mark.svg")
		return asset(buf, "image/svg+xml")
	}
	var ready bool
	if admin && cfg.ShowAdmin {
		if err := s.store.db.QueryRowContext(r.Context(), "SELECT EXISTS(SELECT 1 FROM instance_admin)").Scan(&ready); err != nil {
			http.Error(w, "Unavailable", http.StatusServiceUnavailable)
			return true
		}
	}
	app := web && s.cfg.WebDir != ""
	if cfg.Mode == "web" && app && (!admin || !cfg.ShowAdmin || ready) {
		http.Redirect(w, r, "/app/", http.StatusFound)
		return true
	}
	en := strings.HasPrefix(strings.ToLower(r.Header.Get("Accept-Language")), "en")
	switch r.URL.Query().Get("lang") {
	case "zh":
		en = false
	case "en":
		en = true
	}
	data := adminData{"Site": cfg, "Origin": origin, "WebOrigin": web, "App": app, "Admin": admin && cfg.ShowAdmin, "Setup": !ready && admin && cfg.ShowAdmin, "HTTP": !s.secureTransport(r), "Paused": s.cfg.RegistrationDisabled || s.policy.Load().RegistrationPaused, "En": en}
	var out bytes.Buffer
	if err := landing.Execute(&out, data); err != nil {
		http.Error(w, "Unavailable", http.StatusServiceUnavailable)
		return true
	}
	return asset(out.Bytes(), "text/html; charset=utf-8")
}
