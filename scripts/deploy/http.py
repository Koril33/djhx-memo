"""Bounded resumable HTTP verification; every completed asset retains its SHA check."""
import hashlib
import http.client
import re
import urllib.error
import urllib.request

from deploy.common import DeployError, require

CHUNK = 4 * 1024 * 1024


def fetch(url, expected=None):
    if expected is None:
        try:
            with urllib.request.urlopen(url, timeout=45) as response:
                body = response.read(4 * 1024 * 1024 + 1)
                require(len(body) <= 4 * 1024 * 1024, "HTTP_TOO_LARGE")
                return body
        except (OSError, ValueError, http.client.IncompleteRead) as exc:
            raise DeployError("PUBLIC_HTTP_FAILED") from exc
    total, offset, checksum = expected["size"], 0, hashlib.sha256()
    restarts = 0
    for _ in range((total + CHUNK - 1) // CHUNK + 3):
        end = min(offset + CHUNK, total) - 1
        headers = {"Accept-Encoding": "identity"}
        if total > CHUNK or offset:
            headers["Range"] = f"bytes={offset}-{end}"
        try:
            with urllib.request.urlopen(urllib.request.Request(url, headers=headers), timeout=45) as response:
                require(response.headers.get("Content-Encoding", "identity") == "identity", "UNEXPECTED_CONTENT_ENCODING")
                if response.status == 206:
                    match = re.fullmatch(r"bytes (\d+)-(\d+)/(\d+)", response.headers.get("Content-Range", ""))
                    require(match and tuple(map(int, match.groups())) == (offset, end, total), "INVALID_CONTENT_RANGE")
                    boundary = end + 1
                else:
                    require(response.status == 200, "INVALID_ASSET_HTTP_STATUS")
                    if offset:
                        restarts += 1
                        require(restarts <= 2, "PUBLIC_ASSET_INCOMPLETE")
                        offset, checksum = 0, hashlib.sha256()
                    boundary = total
                while data := response.read(min(1024 * 1024, boundary - offset + 1)):
                    offset += len(data)
                    require(offset <= boundary, "HTTP_TOO_LARGE")
                    checksum.update(data)
        except (OSError, ValueError, http.client.IncompleteRead) as exc:
            if offset == total:
                require(checksum.hexdigest() == expected["sha256"], "PUBLIC_ASSET_MISMATCH")
                return b""
            if isinstance(exc, urllib.error.HTTPError) and exc.code not in {408, 429, 500, 502, 503, 504}:
                raise DeployError("PUBLIC_HTTP_FAILED") from exc
            continue
        if offset == total:
            require(checksum.hexdigest() == expected["sha256"], "PUBLIC_ASSET_MISMATCH")
            return b""
    raise DeployError("PUBLIC_ASSET_INCOMPLETE")
