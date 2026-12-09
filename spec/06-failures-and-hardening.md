# 6. Failures and hardening  [deferred]

This is deferred to a later pass, after the happy path (§2) is agreed. Then we walk through
every step of §2 and ask: "if this step fails, what happens?". What is here was collected
along the way. Items marked **(design)** may still affect the happy path and must be settled
with it.

Agreed already: P6 (fail closed) also applies to fetch.

## 6.1 Failure catalogue  [draft]

Every failure aborts the operation (P6). The developer gets a one-line reason on stderr, and
the details go to the log. Q27 asks whether this catalogue is complete and right.

| #   | Where       | Failure                                                                  | Proposed handling |
|-----|-------------|--------------------------------------------------------------------------|-------------------|
| E1  | sync        | The tree does not exist, or every tracked file is gone at once             | Before the first push (no git dir): nothing to sync. After it: **fail**, with a message (Q28). A missing tree needs an admin; an emptied one looks exactly like an unmounted disk, and committing "everything deleted" would wipe `deploy`. Deleting some files is an ordinary server change. |
| E2  | sync        | The git dir is missing or corrupt, or not a valid clone (§2.4)           | Fail. Needs an admin. |
| E3  | sync        | `deploy` is not checked out (other branch, detached HEAD), in the tree or a submodule | Fail. Someone ran git by hand on the server. |
| E4  | sync        | A file is not readable by the file owner (fish tests 4 and 6: root-owned, mode 600) | Fail. gitofish cannot record it, so it cannot describe the server. |
| E5  | sync        | A stale `index.lock` or another git lock                                 | **Removed, with a warning** (Q29), at the start of SYNC and DEPLOY, in the git dir and its submodules. Safe: only gitofish writes in the git dirs, only under the repo lock (§2.4), which this operation holds; so a git lock found then was left by a crashed run. |
| E6  | sync        | A nested git repo appears in the tree (a directory with its own `.git` that is not a known submodule) | Fail, naming the directory (§6.2, done). `git add` would record only a gitlink, so its content would be invisible to the developer. This is a hiding technique. |
| E7  | sync        | `git add` or `git commit` fails (disk full, quota, permissions on the git dir) | Fail. |
| E8  | sync        | The push to the bare repo fails (sshd, key, gitolite rule, missing submodule repo in gitolite, corrupt bare repo) | Fail. If some submodules were pushed already, that is harmless: they now hold the true state. |
| E9  | sync        | The lock cannot be taken                                                 | Q7. |
| E10 | pre-receive | The push references a submodule commit that does not exist in that submodule's bare repo (the developer forgot to push the submodule) | Reject *before* acceptance. Done by construction: DEPLOY fetches the commit by hash before the ref moves (P8), the fetch fails, and so does the push. |
| E11 | pre-receive | `.gitmodules` points a submodule URL outside this gitolite                | Reject (done: DEPLOY 2 refuses it, which fails the push). Q30. |
| E12 | deploy      | Checkout fails: permissions, disk full                                   | §6.3. |
| E13 | deploy      | The post-checkout or permissions script fails                            | §6.3? Q31. |
| E14 | any         | `sudo` to the file owner fails (sudoers broken)                          | Fail. Needs an admin. |

## 6.2 Hardening git in the tree  [done, Q67]

The git dir sits on the server and could be tampered with. gitofish therefore MUST NOT trust
any setting stored there that can hide changes or run code. The list below was first written
for the git command line; this is what it means with libgit2, measured in the L2 tests
(`tests/hardening.rs`):

- **Not an issue with libgit2:** system and global config (none is read,
  `isolate_from_git_config`), hooks (libgit2 runs none), `core.fsmonitor` and the untracked
  cache (libgit2 has neither), the author identity (always passed explicitly).
- **A changed file whose mtime was put back** (same size) is noticed: libgit2 also compares
  the ctime, which can't be set. No rehashing needed (Q32 answered: no).
- **The git dir's config holds only what gitofish writes** (CREATE, submodules), checked every
  time a repo of the tree is opened: `core.bare = false`, `core.repositoryformatversion = 0`,
  `core.filemode = true` (Q63), `core.logallrefupdates = true`, `core.worktree` (the tree, for
  the superproject), `remote.gitolite.url` and `branch.<b>.remote`/`merge` as CREATE sets them,
  `remote.gitolite.fetch` as libgit2 sets it, and `submodule.<name>.url` to a gitolite repo.
  **Anything else fails the operation** (P6): `core.excludesFile`, `include.path`,
  `core.autocrlf`, `filter.*`, `core.ignoreCase`, … An allowlist, not a list of known
  dangers: a setting nobody thought of is refused too.
- **`info/exclude` and `info/attributes`**, which config can't disable: comments only (libgit2's
  template of `info/exclude` is comments). Rules fail the operation.
- **The assume-unchanged and skip-worktree bits** are cleared in every index before looking for
  changes, with a warning in the log: libgit2 honours them, and a file marked that way changed
  unnoticed in the tests. gitofish never sets them.
- **A git repo made in the tree** (E6): libgit2 lists it as an untracked directory, and adding
  it would record only a gitlink. SYNC fails, naming the directory.

`.gitignore` files in the tree are themselves tracked, so any change to them is a server
change that the developer sees.

