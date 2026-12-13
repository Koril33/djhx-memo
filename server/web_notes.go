package memo

import (
	"context"
	"crypto/hmac"
	"crypto/sha256"
	"database/sql"
	"encoding/base64"
	"encoding/json"
	"errors"
	"net/http"
	"net/url"
	"regexp"
	"sort"
	"strings"
	"time"
	"unicode/utf8"

	"github.com/yuin/goldmark/util"
)

const webDefaultPage = 50
const webMaxPage = 100
const webQueryRows = 25_000
const webQueryBytes = 32 << 20

type webSegment struct {
	Text string `json:"text"`
	Hit  bool   `json:"hit"`
}

type webNoteSummary struct {
	ID            string       `json:"id"`
	Title         string       `json:"title"`
	TitleSegments []webSegment `json:"title_segments"`
	Snippet       string       `json:"snippet"`
	Segments      []webSegment `json:"segments"`
	HitCount      int          `json:"hit_count"`
	Deleted       bool         `json:"deleted"`
	Rev           string       `json:"rev"`
	Seq           string       `json:"seq"`
	CreatedAt     string       `json:"created_at"`
	UpdatedAt     string       `json:"updated_at"`
	Conflict      *Conflict    `json:"conflict"`
	key           webPageKey
}

type webPageKey struct {
	Score int
	Seq   int64
	ID    string
}

// Web pages are current-state keyset pages. They do not promise the fixed
// historical snapshot that the native Pull cursor provides.
func compareWebKeys(left, right webPageKey) int {
	if left.Score != right.Score {
		return right.Score - left.Score
	}
	if left.Seq > right.Seq {
		return -1
	}
	if left.Seq < right.Seq {
		return 1
	}
	return strings.Compare(left.ID, right.ID)
}

func webPageSignature(data []byte, binding, token string) []byte {
	mac := hmac.New(sha256.New, []byte(token))
	_, _ = mac.Write([]byte(binding))
	_, _ = mac.Write(data)
	return mac.Sum(nil)
}

func encodeWebPageKey(key webPageKey, binding, token string) string {
	raw, _ := json.Marshal(key)
	return base64.RawURLEncoding.EncodeToString(append(raw, webPageSignature(raw, binding, token)...))
}

func decodeWebPageKey(cursor, binding, token string) (webPageKey, error) {
	var key webPageKey
	if len(cursor) > 256 {
		return key, apiError("CURSOR_INVALID")
	}
	raw, err := base64.RawURLEncoding.DecodeString(cursor)
	if err != nil || len(raw) <= sha256.Size {
		return key, apiError("CURSOR_INVALID")
	}
	data, signature := raw[:len(raw)-sha256.Size], raw[len(raw)-sha256.Size:]
	if !hmac.Equal(signature, webPageSignature(data, binding, token)) || json.Unmarshal(data, &key) != nil || !uuidPattern.MatchString(key.ID) || key.Seq <= 0 {
		return key, apiError("CURSOR_INVALID")
	}
	return key, nil
}

func webDeletedFlag(value string) (int, bool) {
	switch value {
	case "false":
		return 0, true
	case "true":
		return 1, true
	case "all":
		return -1, true
	}
	return 0, false
}

func (s *Server) webListNotes(w http.ResponseWriter, r *http.Request, a identity, token string) {
	params, err := url.ParseQuery(r.URL.RawQuery)
	if err != nil || r.URL.ForceQuery {
		writeError(w, r, apiError("INVALID_REQUEST"))
		return
	}
	deleted, limit, query, cursor := 0, webDefaultPage, "", ""
	for name, values := range params {
		if len(values) != 1 {
			writeError(w, r, apiError("INVALID_REQUEST"))
			return
		}
		value := values[0]
		switch name {
		case "deleted":
			var valid bool
			deleted, valid = webDeletedFlag(value)
			if !valid {
				err = apiError("INVALID_REQUEST")
			}
		case "query":
			query = strings.TrimSpace(value)
			if !utf8.ValidString(query) || utf8.RuneCountInString(query) > 128 || strings.ContainsRune(query, 0) {
				err = apiError("INVALID_REQUEST")
			}
		case "limit":
			n, invalid := counter(value)
			if invalid != nil || n < 1 || n > webMaxPage {
				err = apiError("INVALID_REQUEST")
			}
			limit = int(n)
		case "cursor":
			cursor = value
		default:
			err = apiError("INVALID_REQUEST")
		}
		if err != nil {
			writeError(w, r, err)
			return
		}
	}
	binding := "djhx-memo:web-note-page:v1\x00" + s.cfg.Epoch + "\x00" + a.UserID + "\x00" + num(int64(deleted)) + "\x00" + query + "\x00"
	var boundary webPageKey
	if cursor != "" {
		boundary, err = decodeWebPageKey(cursor, binding, token)
		if err != nil {
			writeError(w, r, err)
			return
		}
	}
	select {
	case s.webQueries <- struct{}{}:
		defer func() { <-s.webQueries }()
	default:
		w.Header().Set("Retry-After", "1")
		writeError(w, r, apiError("SERVER_BUSY"))
		return
	}
	ctx, cancel := context.WithTimeout(r.Context(), 3*time.Second)
	defer cancel()
	page, err := s.webNotePage(ctx, a, deleted, limit, query, boundary)
	if err == nil {
		err = validIdentity(ctx, s.store.db, a, stamp(s.store.now()))
	}
	if ctx.Err() != nil {
		err = apiError("SERVER_BUSY")
	}
	if err != nil {
		writeError(w, r, err)
		return
	}
	var next *string
	if len(page) > limit {
		page = page[:limit]
		value := encodeWebPageKey(page[limit-1].key, binding, token)
		next = &value
	}
	writeJSON(w, http.StatusOK, struct {
		Notes []webNoteSummary `json:"notes"`
		Next  *string          `json:"next_cursor"`
	}{page, next})
}

func (s *Server) webNotePage(ctx context.Context, a identity, deleted, limit int, query string, boundary webPageKey) (page []webNoteSummary, err error) {
	reader, err := sql.Open("sqlite", s.store.readDSN)
	if err != nil {
		return nil, err
	}
	defer finishRead(reader, &err)
	statement := "SELECT " + noteColumns + " FROM notes WHERE user_id=? AND purged=0 AND (?=-1 OR deleted=?)"
	args := []any{a.UserID, deleted, deleted}
	if query == "" {
		if boundary.ID != "" {
			statement += " AND (seq<? OR (seq=? AND id>?))"
			args = append(args, boundary.Seq, boundary.Seq, boundary.ID)
		}
		statement += " ORDER BY seq DESC,id LIMIT ?"
		args = append(args, limit+1)
	}
	rows, err := reader.QueryContext(ctx, statement, args...)
	if err != nil {
		return nil, err
	}
	defer finishRead(rows, &err)
	page = make([]webNoteSummary, 0, limit+1)
	query = webFold(query)
	count, size := 0, 0
	for rows.Next() {
		note, err := scanNote(rows)
		if err != nil {
			return nil, err
		}
		count++
		size += len(note.Content)
		if query != "" && (count > webQueryRows || size > webQueryBytes) {
			return nil, apiError("PAYLOAD_TOO_LARGE")
		}
		summary, hit, complete := summarizeWebNote(note, query)
		if query != "" && !complete {
			return nil, apiError("ATTACHMENT_INDEX_INCOMPLETE")
		}
		if !hit || (boundary.ID != "" && compareWebKeys(summary.key, boundary) <= 0) {
			continue
		}
		if query == "" {
			page = append(page, summary)
			continue
		}
		at := sort.Search(len(page), func(i int) bool { return compareWebKeys(page[i].key, summary.key) >= 0 })
		if at <= limit {
			if len(page) <= limit {
				page = append(page, webNoteSummary{})
			}
			copy(page[at+1:], page[at:])
			page[at] = summary
		}
	}
	return page, rows.Err()
}

func (s *Server) webGetNote(w http.ResponseWriter, r *http.Request, a identity, id string) {
	if !uuidPattern.MatchString(id) {
		writeError(w, r, apiError("NOT_FOUND"))
		return
	}
	if r.URL.RawQuery != "" || r.URL.ForceQuery {
		writeError(w, r, apiError("INVALID_REQUEST"))
		return
	}
	ctx := r.Context()
	note, err := scanNote(s.store.db.QueryRowContext(ctx, "SELECT "+noteColumns+" FROM notes WHERE user_id=? AND id=? AND purged=0", a.UserID, id))
	if errors.Is(err, sql.ErrNoRows) {
		err = apiError("NOT_FOUND")
	}
	if err == nil {
		err = validIdentity(ctx, s.store.db, a, stamp(s.store.now()))
	}
	if err != nil {
		writeError(w, r, err)
		return
	}
	writeJSON(w, http.StatusOK, note)
}

func webFold(value string) string {
	return strings.Map(func(ch rune) rune {
		if ch >= 'A' && ch <= 'Z' {
			return ch + ('a' - 'A')
		}
		return ch
	}, value)
}

var webPrivateURI = regexp.MustCompile(`(?i)djhx:attachment/sha256/[0-9a-f]{64}(?:\?[a-z0-9._~=&-]*)?`)

// Keep ordinary Markdown searchable as source, but use only the alt text of
// actual private image nodes. Never expose private destination strings in a
// title, search match, or snippet. The second result reports whether the
// projection could be produced within budget.
func webProjection(source string) (string, bool) {
	refs := parseAttachmentReferences(source)
	if !refs.complete {
		return "", false
	}
	if len(refs.images) != 0 {
		var out strings.Builder
		cursor := 0
		for _, image := range refs.images {
			if image.start < cursor {
				return "", false
			}
			out.WriteString(source[cursor:image.start])
			out.WriteString(source[image.start+2 : image.labelEnd-1])
			cursor = image.end
		}
		out.WriteString(source[cursor:])
		lines := strings.Split(out.String(), "\n")
		for i, line := range lines {
			trimmed := strings.TrimSpace(line)
			if strings.HasPrefix(trimmed, "[") && strings.Contains(trimmed, "]:") {
				normalized := util.ResolveEntityNames(util.ResolveNumericReferences(util.UnescapePunctuations([]byte(trimmed))))
				if webPrivateURI.Match(normalized) {
					lines[i] = ""
				}
			}
		}
		source = strings.Join(lines, "\n")
	}
	return webPrivateURI.ReplaceAllString(source, ""), true
}

func summarizeWebNote(note Note, query string) (webNoteSummary, bool, bool) {
	content, complete := webProjection(note.Content)
	if !complete {
		// Keep the note listed (empty title/snippet) but let the caller refuse
		// search rather than silently treating it as a non-match.
		seq, _ := counter(note.Seq)
		return webNoteSummary{
			ID: note.ID, Deleted: note.Deleted, Rev: note.Rev, Seq: note.Seq,
			CreatedAt: note.CreatedAt, UpdatedAt: note.UpdatedAt, Conflict: note.Conflict,
			key: webPageKey{0, seq, note.ID},
		}, true, false
	}
	seq, _ := counter(note.Seq)
	title := noteTitle(content)
	start, end, score, count := 0, 0, 0, 0
	if query != "" {
		folded := webFold(content)
		first := strings.Index(folded, query)
		if first < 0 {
			return webNoteSummary{}, false, true
		}
		start, end = first, first+len(query)
		count = strings.Count(folded, query)
		score = min(count, 20) * 10
		if strings.Contains(webFold(title), query) {
			score += 1000
		}
		if first < 200 {
			score += 20
		}
	}
	forward := 80
	if query != "" {
		forward = 40
	}
	for range 40 {
		if start == 0 {
			break
		}
		_, size := utf8.DecodeLastRuneInString(content[:start])
		start -= size
	}
	for range forward {
		if end == len(content) {
			break
		}
		_, size := utf8.DecodeRuneInString(content[end:])
		end += size
	}
	// Clone so the small page cannot retain full 1 MiB source notes.
	snippet := strings.Clone(content[start:end])
	title = strings.Clone(title)
	return webNoteSummary{
		ID: note.ID, Title: title, TitleSegments: webSegments(title, query), Snippet: snippet, Segments: webSegments(snippet, query), HitCount: count,
		Deleted: note.Deleted, Rev: note.Rev, Seq: note.Seq, CreatedAt: note.CreatedAt, UpdatedAt: note.UpdatedAt, Conflict: note.Conflict,
		key: webPageKey{score, seq, note.ID},
	}, true, true
}

func webSegments(value, query string) []webSegment {
	segments := make([]webSegment, 0, 1)
	if query != "" {
		folded := webFold(value)
		for {
			start := strings.Index(folded, query)
			if start < 0 {
				break
			}
			end := start + len(query)
			if start != 0 {
				segments = append(segments, webSegment{value[:start], false})
			}
			segments = append(segments, webSegment{value[start:end], true})
			value, folded = value[end:], folded[end:]
		}
	}
	if value != "" {
		segments = append(segments, webSegment{value, false})
	}
	return segments
}
