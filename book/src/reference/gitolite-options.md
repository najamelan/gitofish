# gitolite options

gitofish reads its settings per repo from gitolite's configuration, as `option ENV.<name>` lines
in `gitolite.conf`. A repo is managed by gitofish when it has `GTF_TREE`. See gitolite's documentation
on [options](https://gitolite.com/gitolite/options.html) for how `option` lines work.

| Option | Required | Meaning |
|---|---|---|
| `ENV.GTF_TREE` | yes | the tree: an absolute path. Must be new or empty at the first push. |
| `ENV.GTF_GITDIR` | yes | the git dir of the tree: an absolute path, outside the tree |
| `ENV.GTF_RUNTIME_GROUP` | yes | the group the tree is given to. The file owner joins it when you push `gitolite-admin`. |
| `ENV.GTF_BRANCH` | no | the deploy branch; default: the instance's `content.branch` |
| `ENV.GTF_REMOVE_DOT_GIT` | no | `true` or `false` (default): delete the `.git` file in the tree after every deploy |

Each managed repo (and each repo used as one of its submodules) also needs the access rules and
the `uploadpack.allowAnySHA1InWant` setting shown in [Repos and developers](../admins/adding-a-repo.md).
