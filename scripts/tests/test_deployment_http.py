import hashlib
import io
from pathlib import Path
import sys
import unittest
import urllib.error
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from deploy.common import DeployError
from deploy.http import fetch


class Response(io.BytesIO):
    def __init__(self, body, status=200, headers=None):
        super().__init__(body)
        self.status, self.headers = status, headers or {}


class Transfer(unittest.TestCase):
    def verify(self, payload):
        return {"size": len(payload), "sha256": hashlib.sha256(payload).hexdigest()}

    def test_unsolicited_partial_response_is_rejected(self):
        response = Response(b"abc", 206, {"Content-Range": "bytes 0-2/3"})
        with patch("deploy.http.urllib.request.urlopen", return_value=response):
            with self.assertRaisesRegex(DeployError, "INVALID_CONTENT_RANGE"):
                fetch("https://example.test/asset", self.verify(b"abc"))

    def test_temporary_http_error_preserves_already_hashed_bytes(self):
        url = "https://example.test/asset"
        replies = [
            Response(b"abcd", 206, {"Content-Range": "bytes 0-3/8"}),
            urllib.error.HTTPError(url, 503, "busy", {}, None),
            Response(b"efgh", 206, {"Content-Range": "bytes 4-7/8"}),
        ]
        with patch("deploy.http.CHUNK", 4), patch("deploy.http.urllib.request.urlopen", side_effect=replies) as get:
            fetch(url, self.verify(b"abcdefgh"))
        ranges = [call.args[0].get_header("Range") for call in get.call_args_list]
        self.assertEqual(ranges, ["bytes=0-3", "bytes=4-7", "bytes=4-7"])

    def test_permanent_error_does_not_exhaust_the_download_budget(self):
        url = "https://example.test/asset"
        with patch("deploy.http.urllib.request.urlopen", side_effect=urllib.error.HTTPError(url, 404, "", {}, None)) as get:
            with self.assertRaisesRegex(DeployError, "PUBLIC_HTTP_FAILED"):
                fetch(url, self.verify(b"abc"))
        self.assertEqual(get.call_count, 1)

    def test_truncated_transfer_resumes_at_verified_offset(self):
        with patch("deploy.http.CHUNK", 4), patch("deploy.http.urllib.request.urlopen", side_effect=[Response(b"ab",206,{"Content-Range":"bytes 0-3/8"}), Response(b"cdef",206,{"Content-Range":"bytes 2-5/8"}), Response(b"gh",206,{"Content-Range":"bytes 6-7/8"})]) as request:
            fetch("https://example.test/asset", self.verify(b"abcdefgh"))
        self.assertEqual([c.args[0].get_header("Range") for c in request.call_args_list], ["bytes=0-3", "bytes=2-5", "bytes=6-7"])

    def test_wrong_range_rejected(self):
        with patch("deploy.http.CHUNK", 4), patch("deploy.http.urllib.request.urlopen", return_value=Response(b"abcd",206,{"Content-Range":"bytes 1-4/8"})), self.assertRaisesRegex(DeployError,"INVALID_CONTENT_RANGE"):
            fetch("https://example.test/asset", self.verify(b"abcdefgh"))

    def test_complete_corrupt_bytes_rejected(self):
        with patch("deploy.http.urllib.request.urlopen", return_value=Response(b"wrong")), self.assertRaisesRegex(DeployError,"PUBLIC_ASSET_MISMATCH"):
            fetch("https://example.test/asset", self.verify(b"right"))

    def test_ignored_range_restarts_hash_instead_of_concatenating(self):
        with patch("deploy.http.CHUNK",4), patch("deploy.http.urllib.request.urlopen", side_effect=[Response(b"ab"),Response(b"abcdefgh")]):
            fetch("https://example.test/asset", self.verify(b"abcdefgh"))

    def test_no_progress_is_bounded(self):
        with patch("deploy.http.urllib.request.urlopen", side_effect=lambda *a,**kw:Response(b"")) as request, self.assertRaisesRegex(DeployError,"PUBLIC_ASSET_INCOMPLETE"):
            fetch("https://example.test/asset",self.verify(b"abcdef"))
        self.assertEqual(request.call_count,4)

    def test_excess_response_rejected(self):
        with patch("deploy.http.urllib.request.urlopen",return_value=Response(b"abcdefg")),self.assertRaisesRegex(DeployError,"HTTP_TOO_LARGE"):
            fetch("https://example.test/asset",self.verify(b"abcdef"))

    def test_close_error_after_complete_verified_body_is_not_invalid_range(self):
        class CloseError(Response):
            def __exit__(self,*args):
                super().__exit__(*args)
                raise OSError("closed after complete data")
        with patch("deploy.http.urllib.request.urlopen",return_value=CloseError(b"abcdef")) as request:
            fetch("https://example.test/asset",self.verify(b"abcdef"))
        self.assertEqual(request.call_count,1)
