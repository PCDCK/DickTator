"""Offline release mirror tests. No credentials or real installers required."""

import hashlib
import unittest
from unittest.mock import patch

import releases as m


def asset(name, data):
    return {"name": name, "size": len(data), "state": "uploaded",
            "digest": "sha256:" + hashlib.sha256(data).hexdigest()}


class MirrorTests(unittest.TestCase):
    def setUp(self):
        image = b"fixture"
        checksum = (hashlib.sha256(image).hexdigest() + "  DickTator.dmg\n").encode()
        self.source = {m.DMG: image, m.SUM: checksum}
        self.release = {
            "id": 123, "tag_name": "v1.0", "name": "Version 1", "prerelease": True,
            "body": f"{m.GITHUB}/download/v1.0/{m.SUM}\nshasum -a 256 -c {m.SUM}",
            "assets": [asset(k, v) for k, v in self.source.items()],
        }
        self.target = None
        self.files = {}
        self.writes = []
        self.reads = []
        for name in ("gitverse", "download"):
            mock = patch.object(m, name, getattr(self, name))
            mock.start()
            self.addCleanup(mock.stop)

    def download(self, url, limit):
        self.reads.append(url)
        prefix, name = url.rsplit("/", 1)
        if prefix == m.GITHUB + "/download/v1.0":
            return self.source[name]
        self.assertEqual(prefix, m.MIRROR + "/download/v1.0")
        self.assertFalse(self.target["draft"])
        return self.files[name]

    def gitverse(self, path="", method="GET", data=None, filename=None):
        if method == "GET":
            self.assertIn(path, ["/tags/v1.0", "/42"])
            return self.target
        self.writes.append((method, path))
        if filename:
            self.assertTrue(self.target["draft"])
            self.assertNotIn(filename, self.files)
            self.files[filename] = data
            self.target["assets"].append({
                "name": filename, "size": len(data),
                "browser_download_url": f"{m.MIRROR}/download/v1.0/{filename}",
            })
        elif method == "POST":
            self.assertIsNone(self.target)
            self.assertTrue(data["draft"])
            self.target = dict(data, id=42, assets=[])
        else:
            self.assertEqual(method, "PATCH")
            self.assertEqual(set(self.files), set(m.NAMES.values()))
            self.target.update(data)
        return self.target

    def sync(self):
        return m.sync(self.release, ["v1.0"])

    def test_publishes_once_and_rewrites_downloads(self):
        self.sync()
        self.assertFalse(self.target["draft"])
        self.assertTrue(self.target["prerelease"])
        self.assertEqual(self.files["SHA256SUMS.txt"], self.source[m.SUM])
        self.assertIn(m.MIRROR + "/download/v1.0/SHA256SUMS.txt", self.target["body"])
        self.assertIn("-c SHA256SUMS.txt", self.target["body"])
        self.writes.clear()
        self.reads.clear()
        self.sync()
        self.assertFalse(self.writes)
        self.assertEqual(self.reads, [m.MIRROR + "/download/v1.0/SHA256SUMS.txt"])
        self.reads.clear()
        m.sync(self.release, ["v1.0"], full=True)
        self.assertEqual(len(self.reads), 4)
        self.assertFalse(self.writes)
        self.release.update(body="New notes", prerelease=False)
        self.sync()
        self.assertEqual(self.writes, [("PATCH", "/42")])
        self.assertFalse(self.target["prerelease"])

    def test_bad_image_or_checksum_has_no_side_effects(self):
        self.source[m.DMG] = b"damaged"
        with self.assertRaises(m.SyncError):
            self.sync()
        self.source[m.SUM] = b"0" * 64 + b"  DickTator.dmg\n"
        self.release["assets"][1] = asset(m.SUM, self.source[m.SUM])
        with self.assertRaises(m.SyncError):
            self.sync()
        self.assertFalse(self.writes)

    def test_resume_after_interrupted_upload(self):
        upload = m.upload

        def interrupted(release_id, name, data):
            if name != m.DMG:
                raise OSError("interrupted")
            return upload(release_id, name, data)

        with patch.object(m, "upload", side_effect=interrupted):
            with self.assertRaises(OSError):
                self.sync()
        self.assertTrue(self.target["draft"])
        self.assertEqual(list(self.files), [m.DMG])
        self.sync()
        self.assertFalse(self.target["draft"])

    def test_refuses_incomplete_or_duplicate_assets(self):
        image = self.release["assets"][0]
        for files in [[image], [image, image], [image, *self.release["assets"]]]:
            with self.assertRaises(m.SyncError):
                m.inputs(dict(self.release, assets=files))
        self.assertFalse(self.writes)

    def test_refuses_missing_tag_private_draft_and_conflicts(self):
        with self.assertRaises(m.SyncError):
            m.sync(self.release, [])
        self.target = dict(self.release, draft=True, is_authorized_only=False)
        with self.assertRaises(m.SyncError):
            self.sync()
        self.assertFalse(self.writes)
        self.target = None
        self.sync()
        self.writes.clear()
        self.files["SHA256SUMS.txt"] = b"changed"
        with self.assertRaises(m.SyncError):
            self.sync()
        self.assertFalse(self.writes)


if __name__ == "__main__":
    unittest.main()
