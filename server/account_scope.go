package memo

import "errors"

// accountScope selects availability only. Authenticated handlers must still
// bind each request, object, snapshot and quota check to its actual owner.
type accountScope struct {
	all bool
	ids map[string]bool
}

func parseAccountScope(values []string) (accountScope, error) {
	if len(values) == 1 && values[0] == "all" {
		return accountScope{all: true}, nil
	}
	if len(values) == 0 {
		return accountScope{}, errors.New("explicit account scope required")
	}
	scope := accountScope{ids: make(map[string]bool, len(values))}
	for _, id := range values {
		if !uuidPattern.MatchString(id) {
			return accountScope{}, errors.New("invalid account scope")
		}
		scope.ids[id] = true
	}
	return scope, nil
}

func (scope accountScope) permits(id string) bool {
	return scope.ids[id] || (scope.all && uuidPattern.MatchString(id))
}
