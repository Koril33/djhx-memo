package memo

import (
	"context"
	"database/sql"
	"errors"
	"net/http"
	"strconv"
	"strings"
	"time"
)

// A URL identifies one immutable file generation for one grant. It is not an
// object credential: every GET/HEAD checks the current note and publication.
func shareImagePath(token, generation string) string {
	return "/s/" + token + "/i/" + hash("share-image:" + token + ":" + generation)[:32]
}

// Preserve labels (including reference-style images), replacing only the
// parsed image destination. No HTML or private URI is copied into attributes.
func rewriteShareImages(source string, paths map[string]string) (string, map[string]bool) {
	allowed := map[string]bool{}
	refs := parseAttachmentReferences(source)
	if !refs.complete {
		return source, allowed
	}
	var out strings.Builder
	pos := 0
	for _, im := range refs.images {
		path := paths[im.digest]
		if path == "" {
			continue
		}
		if im.start < pos {
			return source, nil
		}
		out.WriteString(source[pos:im.labelEnd])
		out.WriteString("(" + path + ")")
		allowed[path] = true
		pos = im.end
	}
	out.WriteString(source[pos:])
	return out.String(), allowed
}

// Join the *same* authorized note revision, complete index and account's
// publications. A separate Markdown walk below also verifies an actual image
// occurrence: conservative orphan-GC evidence alone never grants public access.
func (s *Server) publishedShareImages(ctx context.Context, token, user, source string) (out map[string]attachmentObject, err error) {
	out = map[string]attachmentObject{}
	if !strings.Contains(source, "![") {
		return out, nil
	}
	rows, err := s.store.db.QueryContext(ctx, `SELECT o.digest,o.generation,o.mime,o.size FROM note_share_states s JOIN notes n ON n.id=s.note_id AND n.user_id=s.user_id JOIN attachment_note_index i ON i.note_id=n.id AND i.user_id=n.user_id AND i.revision=n.rev AND i.complete=1 JOIN attachment_note_refs r ON r.note_id=n.id AND r.user_id=n.user_id JOIN attachment_objects o ON o.user_id=r.user_id AND o.digest=r.digest WHERE s.image_grant=1 AND s.token=? AND s.epoch=? AND s.expires_at>? AND n.user_id=? AND n.deleted=0 AND n.purged=0 AND n.content=? AND o.invalid=0 LIMIT 2049`, token, s.cfg.Epoch, stamp(s.store.now()), user, source)
	if err != nil {
		return nil, err
	}
	defer finishRead(rows, &err)
	for rows.Next() {
		var m attachmentObject
		if err = rows.Scan(&m.Digest, &m.gen, &m.MIME, &m.Size); err != nil {
			return nil, err
		}
		if !uuidPattern.MatchString(m.gen) || m.Size <= 0 || m.Size > attachmentMaxBytes || (m.MIME != "image/jpeg" && m.MIME != "image/png") {
			continue
		}
		out[m.Digest] = m
		if len(out) > 2048 {
			return nil, nil
		}
	}
	return out, rows.Err()
}

func (s *Server) publicImage(ctx context.Context, w http.ResponseWriter, r *http.Request, token, key string, fail func(int)) {
	if s.cfg.ShareTextOnly || s.policy.Load().TextOnly || s.attachments == nil {
		fail(404)
		return
	}
	// Shed public image work before consuming a database connection.
	select {
	case s.shares.images <- struct{}{}:
		defer func() { <-s.shares.images }()
	default:
		fail(503)
		return
	}
	user, source, err := s.store.sharedContent(ctx, token, s.cfg.Epoch, false)
	if errors.Is(err, sql.ErrNoRows) {
		fail(404)
		return
	}
	if err != nil {
		fail(503)
		return
	}
	if !s.shares.enabled(user) || !s.attachments.enabled(identity{UserID: user}) || shareComplexityExceeded(source) {
		fail(404)
		return
	}
	images, err := s.publishedShareImages(ctx, token, user, source)
	if err != nil {
		fail(503)
		return
	}
	var m attachmentObject
	for _, o := range images {
		if shareImagePath(token, o.gen) == "/s/"+token+"/i/"+key {
			m = o
			break
		}
	}
	if m.gen == "" {
		fail(404)
		return
	}
	refs := parseAttachmentReferences(source)
	if _, ok := refs.digests[m.Digest]; !ok || !refs.complete {
		fail(404)
		return
	}
	if !s.shares.takeUnits("public:image-bytes", 8<<20, 16<<20, float64(m.Size)) {
		fail(429)
		return
	}
	if !s.attachments.beginPublicRead() {
		fail(503)
		return
	}
	defer s.attachments.endPublicRead()
	data, err := s.attachments.check(m)
	if errors.Is(err, errAttachmentUnavailable) {
		fail(404)
		return
	}
	if err != nil {
		fail(503)
		return
	}
	current, err := s.publishedShareImages(ctx, token, user, source)
	if err != nil {
		fail(503)
		return
	}
	if current[m.Digest].gen != m.gen {
		fail(404)
		return
	}
	w.Header().Set("Content-Type", m.MIME)
	w.Header().Set("Content-Length", strconv.FormatInt(m.Size, 10))
	w.Header().Set("Cross-Origin-Resource-Policy", "same-origin")
	if r.Method == http.MethodHead {
		w.WriteHeader(200)
		return
	}
	controller := http.NewResponseController(w)
	if err := controller.SetWriteDeadline(time.Now().Add(5 * time.Second)); err == nil {
		defer func() { reportCleanupError(controller.SetWriteDeadline(time.Time{})) }()
	}
	_, _ = w.Write(data)
}
