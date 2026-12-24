"""Prepare the Tauri configuration and update manifest for Linux AppImage releases."""

import argparse
import base64
import json
import os
import re
import sys
from pathlib import Path
from urllib.parse import urlsplit


NUMBER = r"(?:0|[1-9][0-9]*)"
STABLE = re.compile(rf"({NUMBER})\.({NUMBER})\.({NUMBER})")
NIGHTLY = re.compile(rf"({NUMBER})\.({NUMBER})\.({NUMBER})-nightly\.([0-9]{{8}})\.([1-9][0-9]*)")


def release_version(value):
    if not (STABLE.fullmatch(value) or NIGHTLY.fullmatch(value)):
        raise argparse.ArgumentTypeError("expected X.Y.Z or X.Y.Z-nightly.YYYYMMDD.RUN")
    return value


def next_nightly(workspace, tags, date, run):
    """Preview the workspace version, or the patch after the newest stable release."""
    released = [tuple(map(int, m.groups())) for tag in tags if (m := STABLE.fullmatch(tag[1:]))]
    base = tuple(map(int, STABLE.fullmatch(workspace).groups()))
    if released and base <= max(released):
        major, minor, patch = max(released)
        base = (major, minor, patch + 1)
    return release_version(f"{'.'.join(map(str, base))}-nightly.{date}.{run}")


def latest_nightly(tags):
    found = [(tuple(map(int, m.groups())), tag) for tag in tags if (m := NIGHTLY.fullmatch(tag[1:]))]
    if not found:
        raise ValueError("there is no nightly release")
    return max(found)[1]


def print_next_nightly(args):
    print(next_nightly(args.workspace, sys.stdin.read().split(), args.date, args.run_number))


def print_latest_nightly(_args):
    print(latest_nightly(sys.stdin.read().split()))


def set_version(args):
    """Write the release version into the workspace, so every crate reports it."""
    text, count = re.subn(r'(?m)^version = "[^"]+"$', f'version = "{args.version}"',
                          args.manifest.read_text(encoding="utf-8"), count=1)
    if count != 1:
        raise ValueError("no workspace version found")
    args.manifest.write_text(text, encoding="utf-8")


def https_url(value):
    url = urlsplit(value)
    if url.scheme != "https" or not url.netloc or url.username or url.password:
        raise argparse.ArgumentTypeError("expected a public HTTPS URL")
    return value


def write_json(path, content):
    path.write_text(json.dumps(content, indent=2) + "\n", encoding="utf-8")


def release_config(args):
    public_key = os.environ.get("TAURI_SIGNING_PUBLIC_KEY", "").strip()
    if not public_key:
        raise ValueError("TAURI_SIGNING_PUBLIC_KEY is required")
    decoded_key = base64.b64decode(public_key, validate=True)
    if not decoded_key.startswith(b"untrusted comment: "):
        raise ValueError("TAURI_SIGNING_PUBLIC_KEY must contain a Tauri signer public key")
    write_json(args.output, {
        "version": args.version,
        "build": {"beforeBuildCommand": {"script": "trunk build --release --locked", "cwd": "../web"}},
        "bundle": {"targets": ["appimage"], "createUpdaterArtifacts": True},
        "plugins": {"updater": {
            "pubkey": public_key,
            "endpoints": args.endpoints,
            "requireSignedVersion": True,
        }},
    })


def update_manifest(args):
    image = args.appimage
    if image.name != f"Tactibellum_{args.version}_amd64.AppImage":
        raise ValueError("the AppImage filename must match the release version and architecture")
    if urlsplit(args.url).path.rsplit("/", 1)[-1] != image.name:
        raise ValueError("the manifest URL must name the exact AppImage asset")
    with image.open("rb") as source:
        header = source.read(11)
    if header[:4] != b"\x7fELF" or header[8:11] != b"AI\x02":
        raise ValueError("expected a direct AppImage v2, with no archive wrapper")

    signature = image.with_suffix(".AppImage.sig").read_text(encoding="utf-8").strip()
    decoded_signature = base64.b64decode(signature, validate=True).decode("utf-8")
    trusted_comment = next((line for line in decoded_signature.splitlines()
                            if line.startswith("trusted comment: ")), "")
    if not trusted_comment.endswith(f"\tfile:{image.name}\tversion:{args.version}"):
        raise ValueError("the signature must bind the AppImage filename and announced version")
    write_json(args.output, {
        "version": args.version,
        "platforms": {"linux-x86_64": {"url": args.url, "signature": signature}},
    })


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    subparsers = parser.add_subparsers(dest="command", required=True)
    config = subparsers.add_parser("config", help="write a signed Tauri build override")
    config.add_argument("version", type=release_version)
    config.add_argument("output", type=Path)
    config.add_argument("endpoints", type=https_url, nargs="+", help="stable feed, then nightly feed")
    config.set_defaults(run=release_config)
    manifest = subparsers.add_parser("manifest", help="write latest.json for a signed AppImage")
    manifest.add_argument("version", type=release_version)
    manifest.add_argument("appimage", type=Path)
    manifest.add_argument("url", type=https_url)
    manifest.add_argument("output", type=Path)
    manifest.set_defaults(run=update_manifest)
    nightly = subparsers.add_parser("next-nightly", help="print the next nightly version; tags on stdin")
    nightly.add_argument("workspace")
    nightly.add_argument("date")
    nightly.add_argument("run_number")
    nightly.set_defaults(run=print_next_nightly)
    latest = subparsers.add_parser("latest-nightly", help="print the newest nightly tag; tags on stdin")
    latest.set_defaults(run=print_latest_nightly)
    version = subparsers.add_parser("set-version", help="write the version into Cargo.toml")
    version.add_argument("version", type=release_version)
    version.add_argument("manifest", type=Path)
    version.set_defaults(run=set_version)
    args = parser.parse_args()
    try:
        args.run(args)
    except (OSError, ValueError) as error:
        parser.exit(1, f"{error}\n")


if __name__ == "__main__":
    main()
