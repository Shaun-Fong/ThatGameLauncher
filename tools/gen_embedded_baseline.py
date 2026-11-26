"""One-off generator for the built-in baseline.

Reads every regular file under the game directory, computes SHA-256, and
writes the same text format that manifest.rs writes. Run once on the machine
that owns the game installation; the output is embedded into the launcher.
"""

import datetime
import hashlib
import os
import sys
import time

ROOT = r"D:\GTA6.Xbox.v1.0.2.1-CYBERLEEK"
OUT = r"D:\Work\Git\ThatGameLauncher\baseline_embedded.txt"
LOG = r"D:\Work\Git\ThatGameLauncher\baseline_build.log"
CHUNK = 8 * 1024 * 1024
REPARSE = 0x400
FILETIME_EPOCH = 116444736000000000


def log(line):
    stamp = datetime.datetime.now().strftime("%H:%M:%S")
    text = "[%s] %s" % (stamp, line)
    print(text, flush=True)
    with open(LOG, "a", encoding="utf-8") as handle:
        handle.write(text + "\n")


def collect(directory, root, out):
    with os.scandir(directory) as it:
        for entry in it:
            if entry.name.lower().endswith(".torrent"):
                log("SKIP torrent %s" % entry.path)
                continue
            try:
                st = entry.stat(follow_symlinks=False)
            except OSError as exc:
                log("SKIP %s: %s" % (entry.path, exc))
                continue
            if getattr(st, "st_file_attributes", 0) & REPARSE:
                log("SKIP reparse %s" % entry.path)
                continue
            if entry.is_dir(follow_symlinks=False):
                collect(entry.path, root, out)
            elif entry.is_file(follow_symlinks=False):
                rel = os.path.relpath(entry.path, root).replace("/", "\\")
                out.append((rel, st.st_size, st.st_mtime_ns, entry.path))


def main():
    root = os.path.abspath(ROOT)
    if not os.path.isdir(root):
        log("game directory not found: %s" % root)
        return 2
    open(LOG, "w", encoding="utf-8").close()
    files = []
    collect(root, root, files)
    files.sort(key=lambda item: item[0].lower())
    total = sum(item[1] for item in files)
    log("root=%s files=%d bytes=%d" % (root, len(files), total))

    started = time.time()
    done_bytes = 0
    entries = []
    for index, (rel, size, mtime_ns, path) in enumerate(files, 1):
        before = time.time()
        digest = hashlib.sha256()
        with open(path, "rb") as handle:
            while True:
                chunk = handle.read(CHUNK)
                if not chunk:
                    break
                digest.update(chunk)
        elapsed = max(time.time() - before, 0.001)
        done_bytes += size
        mtime = mtime_ns // 100 + FILETIME_EPOCH
        entries.append((rel, size, mtime, digest.hexdigest()))
        speed = size / 1048576.0 / elapsed
        overall = done_bytes / 1048576.0 / max(time.time() - started, 0.001)
        log(
            "%3d/%3d %7.2f MB %6.1f MiB/s (avg %6.1f) %s"
            % (index, len(files), size / 1048576.0, speed, overall, rel)
        )

    created = datetime.datetime.now().strftime("%Y-%m-%d %H:%M:%S")
    lines = [
        "# ThatGameLauncher baseline v1",
        "# created=%s" % created,
        "# game_dir=%s" % root,
    ]
    for rel, size, mtime, sha in entries:
        lines.append("%s\t%d\t%d\t%s" % (sha, size, mtime, rel))

    tmp = OUT + ".tmp"
    with open(tmp, "w", encoding="utf-8", newline="\n") as handle:
        handle.write("\n".join(lines) + "\n")
    os.replace(tmp, OUT)
    log("WROTE %s entries=%d elapsed=%.1fs" % (OUT, len(entries), time.time() - started))
    return 0


if __name__ == "__main__":
    sys.exit(main())
