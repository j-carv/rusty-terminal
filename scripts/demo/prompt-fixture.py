#!/usr/bin/env python3
"""Builds a large git repository for measuring rusty-prompt latency.

Usage: python3 -I scripts/prompt-fixture.py <dir> [dirs] [files_per_dir]
Creates <dir> with `dirs` x 10 sub-directories of `files_per_dir` small files (default 300 x 10 x 10 =
30 000 files), a .gitignore, an ignored `target/` tree with 2 000 files and one commit. Prints nothing
on success.
"""
import os
import subprocess
import sys


def main():
    root = os.path.abspath(sys.argv[1])
    dirs = int(sys.argv[2]) if len(sys.argv) > 2 else 300
    files = int(sys.argv[3]) if len(sys.argv) > 3 else 10
    os.makedirs(root, exist_ok=True)

    def git(*args):
        subprocess.run(["git", "-c", "user.name=Rusty", "-c", "user.email=r@example.com", *args], cwd=root, check=True)

    git("init", "-q", "-b", "main")
    for d in range(dirs):
        for s in range(10):
            p = os.path.join(root, f"pkg{d}", f"mod{s}")
            os.makedirs(p, exist_ok=True)
            for f in range(files):
                with open(os.path.join(p, f"file{f}.rs"), "w") as fh:
                    fh.write(f"// {d} {s} {f}\n" * 5)
    with open(os.path.join(root, ".gitignore"), "w") as fh:
        fh.write("target/\n")
    os.makedirs(os.path.join(root, "target", "debug"), exist_ok=True)
    for i in range(2000):
        with open(os.path.join(root, "target", "debug", f"o{i}.o"), "w") as fh:
            fh.write("x")
    git("add", "-A")
    git("commit", "-q", "-m", "big")


main()
