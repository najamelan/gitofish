# 1. Overview  [agreed]

## 1.1 Purpose

gitofish deploys code to a server through `git push`. It is meant for projects that run
from source files on the server, such as PHP websites and wikis, and for configuration such as
`/etc`.

- The server runs **gitolite**, which holds a **bare repository** for each project and
  manages access for several users.
- Each bare repository is linked by configuration to a **work tree**, a directory on the
  server where the project is deployed (for example the document root of a website).
- A push that gitofish accepts updates the bare repository and deploys the new state to
  the work tree.

## 1.2 Security property

Git is used to detect changes on the server that were not made through gitofish, for example by
an attacker or by an admin editing files by hand.

- The **deployed files are the truth**: after every gitofish operation the bare repo
  mirrors exactly what is on disk, so a fetch shows the developer what is on the server.
- Developers can only push **fast-forward** updates to `deploy`.
- Before every fetch and push, the server commits any change in the work tree (including in
  submodules) and publishes it in the bare repo. A push that does not contain that commit
  is therefore not a fast-forward, and it is **rejected**.
- The developer then has to fetch the server-side commit, inspect it, merge it locally,
  and push again. So a developer cannot silently overwrite a change on the server,
  because it shows up in their history.

Anything that `git add --all` and `git commit` would record counts as a change. gitofish
uses its own hardened git configuration for this (§2.6), so ignore rules come only from the
tracked `.gitignore` files. Changes to those files are themselves visible.

**Assumed attacker:** someone who compromises the *runtime user*, for example through a PHP
vulnerability. The runtime user has the minimum it needs to run the code (§5.1). It cannot
write the code or reach the git dir. It can write only to declared writable paths, such as
an upload directory. Those paths are not tracked, and nothing in them may be executable. A
compromised file owner, hosting user or root is out of scope: such an attacker can change
anything. gitofish should still make that as hard and as visible as is cheap to do.

## 1.3 Terminology

| Term          | Meaning                                                                         |
|---------------|---------------------------------------------------------------------------------|
| dev machine   | The developer's computer, from which they push.                                 |
| server        | The machine running gitolite and gitofish.                                      |
| bare repo     | The gitolite-managed bare repository for a project.                             |
| work tree     | The deployed copy of a project on the server: a separate clone of the bare repo. |
| server commit | A commit created by gitofish on the server to record changes in the work tree.  |
| file owner    | The system user that owns a work tree and runs git in it (`GTF_USER`).          |
| hosting user  | The system user under which a gitolite instance runs (e.g. `gitcontent`).       |
| deploy branch | `deploy`: the one branch of a repo that is deployed to its work tree.              |
| runtime user  | The user the deployed code runs as (e.g. the php-fpm pool user). It is NOT the file owner, and has minimal rights. |
| module        | An optional feature of gitofish (web project, etc, user homes, …).              |

## 1.4 Optional modules

Every module below MUST be optional and selectable at install time:

- **Project deploy**: websites, wikis and other script-based projects.
- **/etc management**: a separate instance, root as the file owner, owners and modes in
  `.gitofish.yml`, package installs recorded (§7). No etckeeper.
- **Home directories** (later, Q14): of `root`, the gitolite user and the PHP/web user.

The fish version's scripts repo (`/root/scripts`, for permissions scripts) is gone: permissions come
from `.gitofish.yml` (Q64). A module can be added after the install by running the installer again
(§3.6); removing one is out of scope.

## 1.5 Components

- **Server side:** one gitolite instance per hosting user (`gitetc` for /etc, `gitcontent` for
  websites), plus the **gitofish server binary** (Rust). Gitolite calls this binary from thin
  trigger and hook scripts, with a subcommand that names the role it plays: `pre_git`,
  `post_receive`, and so on. It replaces the fish scripts `refresh-repo`, `commit-all`,
  `push-all` and `create-repo`, plus the logic in the hooks. Gitolite itself stays as it is.
- **Dev side:** an interactive installer/configurator. It reaches the server over SSH as a
  user with sudo rights, installs everything, generates SSH keys and writes the
  configuration.
