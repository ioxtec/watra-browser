"""Generate release notes and print the bundle version from the repository root."""
import re
import subprocess
from pathlib import Path


def git(*args):
    return subprocess.check_output(["git", *args], text=True).strip()


def version_tuple(version):
    return tuple(map(int, version.split(".")))


def next_version(floor, previous):
    if not previous or floor > previous:
        return floor
    major, minor, patch = previous
    return major, minor, patch + 1


def main():
    manifest = Path("Cargo.toml").read_text()
    floor = version_tuple(re.search(r'^version = "(\d+\.\d+\.\d+)"$', manifest, re.M)[1])
    tags = sorted(
        (version_tuple(tag[1:]), tag)
        for tag in git("tag", "--merged", "HEAD").splitlines()
        if re.fullmatch(r"v\d+\.\d+\.\d+", tag)
    )
    # Reuse the version on a retry, even if publishing failed after tagging.
    current = None
    if tags and git("rev-list", "-1", tags[-1][1]) == git("rev-parse", "HEAD"):
        current, _ = tags.pop()
    previous, tag = tags[-1] if tags else (None, None)
    version = ".".join(map(str, current or next_version(floor, previous)))
    notes = git("log", "--no-merges", "--format=- %s", f"{tag}..HEAD" if tag else "HEAD")
    directory = Path("target/dist")
    directory.mkdir(parents=True, exist_ok=True)
    (directory / "RELEASE_NOTES.md").write_text((notes or f"Watra {version}") + "\n")
    print(version)


if __name__ == "__main__":
    main()
