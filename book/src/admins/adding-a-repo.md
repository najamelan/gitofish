# Adding a repo

After installation, repos, admins and access rules live in gitolite's own admin repo,
`gitolite-admin`, as with any gitolite server. Clone it, edit `conf/gitolite.conf`, push.

## A deployed repo

Copy the block the installer wrote for an existing repo, and change the name and the options:

```text
repo blog

    # Developers: fast-forward and merge on the deploy branch, never rewind or delete it.
    # The file owner: may rewind it, because the deployed files are the truth.
    #
    RWCM    refs/heads/deploy$ = @gitofish-admins
    RW+C    refs/heads/deploy$ = content
    -       refs/heads/deploy$ = @all
    RW+CDM                     = @gitofish-admins
    option  deny-rules = 1

    # The deploy step fetches the pushed commit by hash before any ref points to it.
    #
    config  uploadpack.allowAnySHA1InWant = true

    option  ENV.GTF_TREE           = /srv/gitofish/blog
    option  ENV.GTF_GITDIR         = /var/lib/gitofish/blog.git
    option  ENV.GTF_BRANCH         = deploy
    option  ENV.GTF_RUNTIME_GROUP  = web-blog
    option  ENV.GTF_REMOVE_DOT_GIT = false
```

**Keep the access rules exactly like this.** They are what makes the deploy branch
fast-forward only for developers, while gitofish may record server changes. `content` is the file
owner; use your configured name if you changed it.

The options are described in [gitolite options](../reference/gitolite-options.md). A repo is
managed by gitofish when it has `GTF_TREE`.

## The runtime group

When you push `gitolite-admin`, gitofish adds the file owner to the repo's runtime group, so that
it can give the tree to that group. Only groups allowed by `runtime_groups` in the installer
configuration are accepted (default: `www-data` and `web-*`), and never groups with root rights
(`sudo`, `disk`, `docker`, …), whatever the configuration says. A refused group shows up in the
output of your `gitolite-admin` push. The first push to the repo then fails.

The group must exist before you push `gitolite-admin`.

## The deploy branch

`GTF_BRANCH` names it. Without it, the instance's default applies (`content.branch` of the
installation, `deploy` by default). The access rules must name the same branch.

gitofish also points the bare repo's `HEAD` at the deploy branch, so that a clone checks it out.

## A repo used only as a submodule

The same access rules, and the `config` line, but no `GTF_*` options: it has no tree of its own.
Its files are deployed as part of the site that uses it.

## Removing a repo

Remove it from `gitolite.conf`. gitofish doesn't delete anything: remove the tree, the git dir
(`GTF_GITDIR`) and its claim (`/var/lib/gitofish/claims/<repo>`) yourself, and the bare repo as
gitolite documents.
