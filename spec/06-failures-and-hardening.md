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
| E1  | sync        | The tree does not exist                                                  | Fine before the first push (nothing to sync, P3 trivially holds: the bare repo is empty or not deployed yet). **[open]** Q28: if the tree is missing but has been deployed before, it is an error. |
| E2  | sync        | The git dir is missing or corrupt, or not a valid clone (§2.4)           | Fail. Needs an admin. |
| E3  | sync        | `deploy` is not checked out (other branch, detached HEAD), in the tree or a submodule | Fail. Someone ran git by hand on the server. |
| E4  | sync        | A file is not readable by the file owner (fish tests 4 and 6: root-owned, mode 600) | Fail. gitofish cannot record it, so it cannot describe the server. |
| E5  | sync        | A stale `index.lock` or another git lock                                 | Fail. Q29: should gitofish remove locks older than N minutes? |
| E6  | sync        | A nested git repo appears in the tree (a directory with its own `.git` that is not a known submodule) | Fail. `git add` would record only a gitlink, so its content would be invisible to the developer. This is a hiding technique. |
| E7  | sync        | `git add` or `git commit` fails (disk full, quota, permissions on the git dir) | Fail. |
| E8  | sync        | The push to the bare repo fails (sshd, key, gitolite rule, missing submodule repo in gitolite, corrupt bare repo) | Fail. If some submodules were pushed already, that is harmless: they now hold the true state. |
| E9  | sync        | The lock cannot be taken                                                 | Q7. |
| E10 | pre-receive | The push references a submodule commit that does not exist in that submodule's bare repo (the developer forgot to push the submodule) | Reject *before* acceptance. This is a new check, which fish does not have. |
| E11 | pre-receive | `.gitmodules` points a submodule URL outside this gitolite                | Reject. Q30. |
| E12 | deploy      | Checkout fails: permissions, disk full                                   | §6.3. |
| E13 | deploy      | The post-checkout or permissions script fails                            | §6.3? Q31. |
| E14 | any         | `sudo` to the file owner fails (sudoers broken)                          | Fail. Needs an admin. |

## 6.2 Hardening git in the tree  [draft]

The git dir sits on the server and could be tampered with. gitofish therefore MUST NOT trust
any setting stored there that can hide changes or run code. On every git invocation in a tree
or submodule, gitofish MUST:

- Ignore system and global config (`GIT_CONFIG_NOSYSTEM=1`, `GIT_CONFIG_GLOBAL=/dev/null`),
  and pass the author identity explicitly.
- Override these settings on the command line:
  - `core.hooksPath=/dev/null`: no hooks.
  - `core.fsmonitor=false`: `fsmonitor` can run arbitrary commands and can hide changes.
  - `core.excludesFile=/dev/null`.
  - `core.fileMode=true` (Q63).
  - `core.trustctime=true` and `core.checkStat=default`, so that a file with a forged
    mtime is still noticed.
  - `core.untrackedCache=false`.
  - `core.symlinks=true`.
  - `core.ignoreCase=false`.
  - `core.autocrlf=false`.
  - `diff.external`, `filter.*` and similar: not used, or neutralised.
- Verify that `$GIT_DIR/info/exclude` is absent or empty. Config cannot disable it, so it
  has to be checked.
- Clear `assume-unchanged` and `skip-worktree` bits before checking status. Otherwise a file
  marked that way can be modified without git noticing.
- **[open]** Q32: also rebuild the index from scratch (rehash every file) on every sync? That
  defeats all index tricks, but costs time on large trees.

`.gitignore` files in the tree are themselves tracked, so any change to them is a server
change that the developer sees.

