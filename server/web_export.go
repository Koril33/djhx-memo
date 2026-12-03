package memo

import (
	"net/http"
	"net/url"
)

func (s *Server) webExport(w http.ResponseWriter, r *http.Request, a identity) {
	params, err := url.ParseQuery(r.URL.RawQuery)
	if err != nil || r.URL.ForceQuery || (params.Has("deleted") && params.Has("note_id")) {
		writeError(w, r, apiError("INVALID_REQUEST"))
		return
	}
	if err := s.webEpoch(r); err != nil {
		writeError(w, r, err)
		return
	}
	selection := exportSelection{web: true}
	mode := ""
	for key, values := range params {
		var valid bool
		switch key {
		case "deleted":
			selection.deleted, valid = webDeletedFlag(values[0])
			valid = valid && len(values) == 1
		case "attachments":
			mode = values[0]
			valid = len(values) == 1 && (mode == "complete" || mode == "text")
		case "note_id":
			valid = true
			seen := map[string]struct{}{}
			for _, id := range values {
				_, duplicate := seen[id]
				if !uuidPattern.MatchString(id) || duplicate || len(seen) == webMaxPage {
					valid = false
					break
				}
				seen[id] = struct{}{}
			}
			selection.ids = values
		}
		if !valid {
			writeError(w, r, apiError("INVALID_REQUEST"))
			return
		}
	}
	s.exportNotes(w, r, a, selection, mode)
}

func (s *Server) webEpoch(r *http.Request) error {
	values := r.Header.Values(attachmentEpochHeader)
	if len(values) != 1 || !uuidPattern.MatchString(values[0]) {
		return apiError("INVALID_REQUEST")
	}
	if values[0] != s.cfg.Epoch {
		return apiError("SYNC_EPOCH_MISMATCH")
	}
	return nil
}
