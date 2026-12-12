package memo

import (
	"net/http"
	"os"
	"path"
	"regexp"
	"strings"
)

var webAssetName = regexp.MustCompile(`^assets/[A-Za-z0-9_.-]+-[A-Za-z0-9_-]{6,}\.[A-Za-z0-9]+$`)

// serveWebAssets exposes only the Vite entry point, built assets and licenses.
// The directory belongs to the operator and is replaced by deployment tooling.
func (s *Server) serveWebAssets(w http.ResponseWriter, r *http.Request) {
	if s.webOrigin == nil || s.cfg.WebDir == "" ||
		!strings.EqualFold(r.Host, s.webOrigin.Host) || !s.webTransportAllowed(r) {
		http.NotFound(w, r)
		return
	}
	if r.Method != http.MethodGet && r.Method != http.MethodHead {
		w.Header().Set("Allow", "GET, HEAD")
		w.WriteHeader(http.StatusMethodNotAllowed)
		return
	}
	if r.URL.Path == "/app" {
		http.Redirect(w, r, "/app/", http.StatusPermanentRedirect)
		return
	}
	if r.URL.Path != r.URL.EscapedPath() {
		http.NotFound(w, r)
		return
	}
	name := strings.TrimPrefix(r.URL.Path, "/app/")
	cache := "no-store"
	switch {
	case webAssetName.MatchString(name):
		cache = "public, max-age=31536000, immutable"
	case name == "THIRD_PARTY_NPM_NOTICES.txt":
	case name == "" || isWebClientRoute(name):
		name = "index.html"
	default:
		http.NotFound(w, r)
		return
	}
	root, err := os.OpenRoot(s.cfg.WebDir)
	if err != nil {
		http.NotFound(w, r)
		return
	}
	defer func() { reportCleanupError(root.Close()) }()
	file, err := root.Open(name)
	if err != nil {
		http.NotFound(w, r)
		return
	}
	defer func() { reportCleanupError(file.Close()) }()
	info, err := file.Stat()
	if err != nil || !info.Mode().IsRegular() {
		http.NotFound(w, r)
		return
	}
	w.Header().Set("Cache-Control", cache)
	w.Header().Set("Referrer-Policy", "strict-origin")
	w.Header().Set("X-Robots-Tag", "noindex, nofollow, noarchive")
	w.Header().Set("Content-Security-Policy", "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' blob:; connect-src 'self'; font-src 'self'; worker-src 'self'; frame-src 'self'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'; object-src 'none'")
	http.ServeContent(w, r, name, info.ModTime(), file)
}

func isWebClientRoute(name string) bool {
	// Deep links carry only an application path; missing resources still 404.
	return path.Clean(name) == name && len(name) <= 128 &&
		(name == "notes" || name == "trash" ||
			strings.HasPrefix(name, "notes/") && uuidPattern.MatchString(strings.TrimPrefix(name, "notes/")))
}
