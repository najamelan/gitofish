# Installer configuration

The installer reads one YAML file. `installer/example.yml` in the repository shows every key with
its default, and is the authority; this page summarises it. Relative paths are relative to the
configuration file.

| Key | Default | Meaning |
|---|---|---|
| `server.host` | required | the ssh host, as you would pass it to `ssh`; the user must be able to `sudo -n` |
| `server.ssh_config` | `~/.ssh/config` | an ssh config file to use instead |
| `server.host_name` | the server's hostname | used in the default email of server commits; the server isn't renamed |
| `binary` | a placeholder | the static gitofish binary to install |
| `paths.gitolite` | `/usr/local/lib/gitolite` | gitolite itself |
| `paths.gitofish` | `/usr/local/lib/gitofish` | the binary and its helpers |
| `paths.bin` | `/usr/local/bin` | where the `gitolite` command is linked |
| `paths.git_dirs` | `/var/lib/gitofish` | the git dirs, locks and claims |
| `paths.trees` | `/srv/gitofish` | the default parent of the trees |
| `groups.gitolite` | `gitolite` | may run gitolite |
| `groups.gitofish` | `gitofish` | may run gitofish |
| `runtime_groups` | `[www-data, web-*]` | groups the file owner may join: names or globs. Groups with root rights are always refused. |
| `lock_timeout` | `600` | seconds a push, fetch or apt run waits for another operation on the same repo before it gives up |
| `content.hosting_user` | `gitcontent` | runs gitolite; developers ssh in as this user |
| `content.hosting_home` | `/home/gitcontent` | its home, with the bare repos |
| `content.file_owner` | `content` | owns the trees and git dirs |
| `content.branch` | `deploy` | the default deploy branch, also for repos added later |
| `content.identity.name` | the file owner | author of server commits |
| `content.identity.email` | `<file owner>@<host name>` | |
| `content.admins` | at least one | `name` (gitolite user name) and `key` (public key file) |
| `content.repos` | | the repos created at install, see below |

Each entry of `content.repos`:

| Key | Default | Meaning |
|---|---|---|
| `name` | required | the gitolite repo name |
| `runtime_group` | required to deploy | the group of the user that runs the code |
| `tree` | `<paths.trees>/<name>` | where it is deployed |
| `git_dir` | `<paths.git_dirs>/<name>.git` | its git dir |
| `branch` | `content.branch` | its deploy branch |
| `remove_dot_git` | `false` | delete the `.git` file in the tree after every deploy |
| `deploy` | `true` | `false`: a repo used only as a submodule, without a tree |

## The full example

`installer/example.yml`, with every key and its default:

```yaml
{{#include ../../../installer/example.yml}}
```
