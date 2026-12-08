# 5. Users, ownership and permissions  [open]

## 5.1 Principles

- Least privilege everywhere (P5).
- **The runtime user** (php-fpm and so on) is a separate user from the file owner.
  - It MUST NOT be able to write the tree.
  - It MUST NOT be able to read or write the git dir.
  - On directories it gets only `x` (traverse), not `r` (list), unless the application needs
    a listing.
  - On files it gets only what the interpreter needs. **Note:** PHP files are not executed
    through `execve`; php-fpm `open()`s and *reads* them. So the runtime user needs `r` on
    `.php` files, and the `x` bit is irrelevant for them. Rule: the tightest permissions that
    still work.
  - It can write only to declared writable paths, such as a WordPress upload directory.
    These are **not tracked** by git (they are ignored), and nothing in them may be
    executable, including as PHP. This is done by the root-owned permissions script (FIX-PERMISSIONS), not by gitofish.
- Refinement of who owns the git dir (Q9) is deferred until the flow is settled.

## 5.2 To define

For every file and directory gitofish touches:

- **Owner and group of each file:** bare repo, work tree, git dir, submodules, hooks and
  config.
- **Which user each step runs as:** gitolite user, file owner, root via sudo. Also the exact
  sudoers rules.
- **Modes of files and directories:** git tracks only the exec bit; how other modes are
  restored on deploy (the post-checkout script, etckeeper).
