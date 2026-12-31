"""Mirror public DickTator macOS releases after the Git refs have been verified."""

import hashlib
import http.client
import json
import os
import re
import secrets
import subprocess
import sys
import urllib.request

GITHUB = "https://github.com/elaylama/DickTator/releases"
MIRROR = "https://gitverse.ru/elay/DickTator/releases"
DESTINATION = "/repos/elay/DickTator/releases"
DMG = "DickTator.dmg"
SUM = DMG + ".sha256"
# The release API rejects DickTator.dmg.sha256. Keep the checksum bytes intact.
NAMES = {DMG: DMG, SUM: "SHA256SUMS.txt"}
LIMITS = {DMG: 128 * 1024 * 1024, SUM: 1024}


class SyncError(Exception):
    pass


def gitverse(path="", method="GET", data=None, filename=None):
    """Keep the job credential on the GitVerse API host, including on redirects."""
    headers = {
        "Accept": "application/vnd.gitverse.object+json;version=1",
        "Authorization": "Bearer " + os.environ["GITVERSE_TOKEN"],
    }
    if filename:
        boundary = secrets.token_hex(24)
        headers["Content-Type"] = "multipart/form-data; boundary=" + boundary
        data = b"".join([
            f'--{boundary}\r\nContent-Disposition: form-data; name="attachment"; '
            f'filename="{filename}"\r\nContent-Type: application/octet-stream\r\n\r\n'.encode(),
            data, f"\r\n--{boundary}--\r\n".encode(),
        ])
    elif data is not None:
        headers["Content-Type"] = "application/json"
        data = json.dumps(data).encode()

    client = http.client.HTTPSConnection("api.gitverse.ru", timeout=120)
    try:
        client.request(method, DESTINATION + path, data, headers)
        response = client.getresponse()
        if response.status >= 300:
            try:
                code = json.load(response)["error"]["code"]
            except (ValueError, KeyError, TypeError):
                code = "unknown"
            if (method == "GET" and path.startswith("/tags/") and response.status == 404
                    and code == "RELEASE_OR_TAG_NOT_FOUND"):
                return None
            raise SyncError(f"GitVerse {method} {path} HTTP {response.status} ({code})")
        return json.load(response)
    finally:
        client.close()


def upload(release_id, name, data):
    return gitverse(f"/{release_id}/assets?name={name}", "POST", data, name)


def download(url, limit):
    with urllib.request.urlopen(url, timeout=120) as response:
        data = response.read(limit + 1)
        if response.status != 200 or not response.url.startswith("https://") or len(data) > limit:
            raise SyncError("Unexpected download response")
        return data


def source_releases():
    # The GitHub workflow publishes a data-only branch. Never check out or run its contents.
    raw = subprocess.check_output(["git", "show", "refs/upstream/heads/release-index:releases.json"])
    return json.loads(raw)


def verify(asset, data):
    if (len(data) != asset["size"] or
            "sha256:" + hashlib.sha256(data).hexdigest() != asset["digest"]):
        raise SyncError(f'Bad size or SHA-256 for {asset["name"]}')


def verify_checksum(assets, data):
    verify(assets[SUM], data)
    expected = assets[DMG]["digest"][7:] + "  " + DMG
    if data.decode("ascii").rstrip("\r\n") != expected:
        raise SyncError("Checksum does not match the GitHub DMG digest")


def inputs(release):
    files = [a for a in release["assets"] if a["name"] in NAMES]
    assets = {a["name"]: a for a in files}
    if len(files) != 2 or assets.keys() != NAMES.keys():
        raise SyncError("Expected a DMG and its checksum")
    for name, a in assets.items():
        if (a["state"] != "uploaded" or not 0 < a["size"] <= LIMITS[name]
                or not re.fullmatch(r"sha256:[0-9a-f]{64}", a.get("digest") or "")):
            raise SyncError(f"Missing digest, incomplete upload or invalid size for {name}")
    return assets


def check_files(target, assets, partial=False):
    files = {a["name"]: a for a in target["assets"]}
    if len(files) != len(target["assets"]) or set(files) - set(NAMES.values()):
        raise SyncError("Unexpected GitVerse attachment")
    for src, dst in NAMES.items():
        if partial and dst not in files:
            continue
        link = f'{MIRROR}/download/{target["tag_name"]}/{dst}'
        if (dst not in files or files[dst]["size"] != assets[src]["size"]
                or files[dst]["browser_download_url"] != link):
            raise SyncError(f"Missing or conflicting GitVerse file {dst}")
    return files


def check_downloads(target, assets, full):
    files = check_files(target, assets)
    verify_checksum(assets, download(files[NAMES[SUM]]["browser_download_url"], LIMITS[SUM]))
    if full:
        verify(assets[DMG], download(files[DMG]["browser_download_url"], LIMITS[DMG]))


def sync(release, tags, full=False):
    tag = release["tag_name"]
    if tag not in tags or not re.fullmatch(r"v[0-9][0-9A-Za-z._-]*", tag):
        raise SyncError("Expected a version tag from the verified GitHub snapshot")
    assets = inputs(release)
    target = gitverse("/tags/" + tag)
    source_url = f"{GITHUB}/download/{tag}/"
    notes = (release["body"] or "").replace(source_url, f"{MIRROR}/download/{tag}/")
    notes = notes.replace(SUM, NAMES[SUM]).rstrip()
    if "shasum -a 256 -c" not in notes:
        notes += "\n\n### SHA-256\n\n```sh\ncd ~/Downloads && shasum -a 256 -c SHA256SUMS.txt\n```"
    metadata = {
        "name": release["name"] or tag,
        "body": notes,
        "prerelease": release["prerelease"],
        "tag_name": tag,
        "draft": False,
        "is_authorized_only": False,
    }
    marker = (f'<!-- DickTator GitHub release {release["id"]} '
              f'{assets[DMG]["digest"]} {assets[SUM]["digest"]} -->')
    if target:
        if target["tag_name"] != tag or target["is_authorized_only"]:
            raise SyncError("Unexpected or restricted GitVerse release")
        if not target["draft"]:
            unchanged = all(target[key] == value for key, value in metadata.items())
            if full:
                verify_checksum(assets, download(source_url + SUM, LIMITS[SUM]))
                verify(assets[DMG], download(source_url + DMG, LIMITS[DMG]))
            check_downloads(target, assets, full or not unchanged)
            if unchanged:
                return "verified both downloads" if full else "verified"
            updated = gitverse(f'/{target["id"]}', "PATCH", metadata)
            if any(updated[key] != value for key, value in metadata.items()):
                raise SyncError("GitVerse metadata update failed")
            return "updated notes"
        if target["body"] != marker:
            raise SyncError("Refusing to publish an unrelated draft")
        check_files(target, assets, partial=True)

    checksum = download(source_url + SUM, LIMITS[SUM])
    verify_checksum(assets, checksum)
    image = download(source_url + DMG, LIMITS[DMG])
    verify(assets[DMG], image)
    if not target:
        draft = dict(metadata, body=marker, draft=True, target_commitish="main")
        target = gitverse("", "POST", draft)
    if not target["draft"] or target["body"] != marker or target["tag_name"] != tag:
        raise SyncError("GitVerse did not create the expected draft")
    present = check_files(target, assets, partial=True)
    for name, data in [(DMG, image), (NAMES[SUM], checksum)]:
        if name not in present:
            upload(target["id"], name, data)

    path = f'/{target["id"]}'
    draft = gitverse(path)
    if not draft["draft"] or draft["body"] != marker or draft["tag_name"] != tag:
        raise SyncError("Draft changed during upload")
    check_files(draft, assets)
    published = gitverse(path, "PATCH", metadata)
    if any(published[key] != value for key, value in metadata.items()):
        raise SyncError("Release did not become public")
    check_downloads(published, assets, True)
    return "published and verified"


def main():
    # The preceding workflow step matched these exact tags against GitVerse.
    tags = subprocess.check_output([
        "git", "for-each-ref", "--format=%(refname:strip=3)", "refs/upstream/tags"
    ], text=True).splitlines()
    failed = False
    for release in sorted(source_releases(), key=lambda r: r["published_at"]):
        try:
            status = sync(release, tags, full="--verify-all" in sys.argv)
            print(f'Mirror: {release["tag_name"]} {status}')
        except (SyncError, OSError, http.client.HTTPException, ValueError, KeyError) as error:
            failed = True
            reason = str(error) if isinstance(error, SyncError) else type(error).__name__
            print(f'Mirror: GitHub release {release["id"]} failed ({reason})', file=sys.stderr)
    return int(failed)


if __name__ == "__main__":
    sys.exit(main())
