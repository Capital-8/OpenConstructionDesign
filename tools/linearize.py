#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""A linear copy of a release head on top of main, which takes linear history only.

  python tools/linearize.py <main> <old-base> <head> [--fold <sha>]...

<old-base> is the commit of the last release head that <head> was built on. Each first-parent commit of
<old-base>..<head> becomes one commit on <main> with the same author, committer and message. Its tree is
that commit's snapshot plus what <main> has over <old-base>, so inner merges cannot conflict. A merge
commit and every --fold commit are folded into the commit before them. Prints the new head; no ref moves.
"""
import os
import subprocess
import sys

META = ("GIT_AUTHOR_NAME", "GIT_AUTHOR_EMAIL", "GIT_AUTHOR_DATE",
        "GIT_COMMITTER_NAME", "GIT_COMMITTER_EMAIL", "GIT_COMMITTER_DATE")


def git(*args, **kw):
    return subprocess.run(["git", *args], check=True, capture_output=True, **kw).stdout


def line(*args):
    return git(*args).decode().strip()


def onto(main, base, commit):
    """The tree of `commit` with the changes of `main` over `base`."""
    r = subprocess.run(["git", "merge-tree", "--write-tree", f"--merge-base={base}", main, commit], capture_output=True)
    if r.returncode:
        sys.exit(f"conflict between main and {commit}:\n{r.stdout.decode(errors='replace')[:1500]}")
    return r.stdout.decode().split()[0]


def messages(rng):
    """{commit: (environment that keeps its author and committer, message)}, in one call: git starts slowly."""
    parts = git("log", "--first-parent", "-z", "--format=%H%x00%an%x00%ae%x00%aI%x00%cn%x00%ce%x00%cI%x00%B", rng).split(b"\0")
    out = {}
    for i in range(0, len(parts) - 7, 8):
        commit, *who, text = parts[i:i + 8]
        env = dict(os.environ, **{k: v.decode() for k, v in zip(META, who)})
        out[commit.decode()] = env, text.rstrip(b"\n") + b"\n"
    return out


def linearize(main, base, head, fold=()):
    main, base, head = (line("rev-parse", "--verify", f"{x}^{{commit}}") for x in (main, base, head))
    fold = {line("rev-parse", "--verify", f"{x}^{{commit}}") for x in fold}
    chain = [c.split() for c in line("rev-list", "--reverse", "--first-parent", "--parents", f"{base}..{head}").splitlines()]
    if not chain or chain[0][1] != base:
        sys.exit(f"{base[:9]} is not on the first-parent chain of {head[:9]}")
    unknown = fold - {c[0] for c in chain}
    if unknown:
        sys.exit(f"--fold commits not on the chain: {', '.join(sorted(unknown))}")
    said = messages(f"{base}..{head}")
    made = []  # (new commit, its tree, the commit that gave its message)
    start = line("rev-parse", f"{main}^{{tree}}")
    for commit, *parents in chain:
        tree = onto(main, base, commit)
        if len(parents) > 1 or commit in fold:
            if not made:
                sys.exit(f"{commit[:9]} has no commit before it to be folded into")
            source = made.pop()[2]
        else:
            source = commit
        parent, before = made[-1][:2] if made else (main, start)
        if tree == before:
            continue
        env, text = said[source]
        made.append((git("commit-tree", tree, "-p", parent, "-F", "-", env=env, input=text).decode().strip(), tree, source))
    new = made[-1][0] if made else main
    if line("rev-parse", f"{new}^{{tree}}") != onto(main, base, head):
        sys.exit("the tree of the result is not the tree of the head")
    if line("rev-list", "--count", "--merges", f"{main}..{new}") != "0":
        sys.exit("the result has merge commits")
    print(f"{len(chain)} commits of the head -> {len(made)} on {main[:9]}", file=sys.stderr)
    return new


if __name__ == "__main__":
    args = sys.argv[1:]
    fold = [args[i + 1] for i, a in enumerate(args[:-1]) if a == "--fold"]
    rest = [a for i, a in enumerate(args) if a != "--fold" and (i == 0 or args[i - 1] != "--fold")]
    if len(rest) != 3:
        sys.exit(__doc__)
    print(linearize(*rest, fold=fold))
