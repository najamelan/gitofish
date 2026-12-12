# Repos and developers: gitolite-admin

After installation, repos, developers and access rights live in gitolite's own admin repo,
`gitolite-admin`, as on any gitolite server: clone it, change it, push. gitolite applies the change
when you push.

This chapter covers what gitofish needs. For everything else, see gitolite's own documentation:

- [basic administration](https://gitolite.com/gitolite/basic-admin.html): the admin repo, adding and
  removing users and repos;
- [the conf file](https://gitolite.com/gitolite/conf.html): groups, repos, access rules;
- [access rule matching](https://gitolite.com/gitolite/conf-2.html#access-control-rule-matching) and
  [the types of write](https://gitolite.com/gitolite/conf-2.html#appendix-1-different-types-of-write-operations)
  (`RW+CDM`): how the rules below work, deny rules included;
- [options](https://gitolite.com/gitolite/options.html): `option` lines, as gitofish's
  [`option ENV.GTF_*`](../reference/gitolite-options.md).

```sh
git clone gitcontent@server.example.org:gitolite-admin
cd gitolite-admin
```

Its branch is the instance's default branch, `deploy` unless you changed `content.branch`, not
`master`: gitolite applies whatever branch the admin repo's `HEAD` names.

It holds two things:

```text
gitolite-admin/
├── conf/
│   └── gitolite.conf      # repos and access rules
└── keydir/
    └── alice.pub          # one public ssh key per user: the file name is the user name
```

## The configuration after the tutorial

This is what the installer writes for the [tutorial](../tutorial.md)'s configuration:

```text
# Initial configuration written by the gitofish installer. From now on, edit it in gitolite-admin.
#
# For every repo gitofish deploys (and every repo used as one of its submodules), keep the access
# rules as they are, apart from who the developers are: see the gitofish book, "Repos and
# developers: gitolite-admin". gitofish warns on a push to gitolite-admin that breaks them.

@gitofish-admins = alice

repo gitolite-admin
    RW+ = @gitofish-admins

repo website

    # Developers: fast-forward and merge on the deploy branch, never rewind or delete it (P4).
    # The file owner: may rewind it, because the deployed files are the truth (P3).
    #
    RWCM    refs/heads/deploy$ = @gitofish-admins
    RW+C    refs/heads/deploy$ = content
    -       refs/heads/deploy$ = @all
    RW+CDM            = @gitofish-admins
    option  deny-rules = 1

    # The deploy step fetches the pushed commit by hash before any ref points to it (P8).
    #
    config  uploadpack.allowAnySHA1InWant = true

    option  ENV.GTF_TREE           = /srv/gitofish/website
    option  ENV.GTF_GITDIR         = /var/lib/gitofish/website.git
    option  ENV.GTF_BRANCH         = deploy
    option  ENV.GTF_RUNTIME_GROUP  = www-data
    option  ENV.GTF_REMOVE_DOT_GIT = false
```

Line by line, for `website`:

| Line | Meaning |
|---|---|
| `RWCM refs/heads/deploy$ = @gitofish-admins` | the admins may create the deploy branch and push fast-forwards and merges to it |
| `RW+C refs/heads/deploy$ = content` | the file owner may also rewind it: it records server changes, and the tree is the truth |
| `- refs/heads/deploy$ = @all` | nobody else may touch the deploy branch, and nobody may delete it |
| `RW+CDM = @gitofish-admins` | the admins may do anything with the other branches |
| `option deny-rules = 1` | gitolite's option to honour `-` rules when it checks read access too; the installer always sets it |
| `config uploadpack.allowAnySHA1InWant = true` | gitofish fetches the pushed commit by hash, before the branch points to it |
| `option ENV.GTF_*` | where and how gitofish deploys, see [gitolite options](../reference/gitolite-options.md) |

**Keep the access rules of managed repos exactly like this,** apart from who the developers are.
They are what makes the deploy branch fast-forward only for developers, while gitofish may record
server changes. `content` is the file owner; use your configured name if you changed it.

## Adding a developer

Put their public key in `keydir`, named after them, and give them rights. To let `bob` deploy
`website` without making him an admin of the server, define a group of developers:

```sh
cp ~/bob.pub keydir/bob.pub
```

```text
@gitofish-admins = alice
@website-devs    = alice bob

repo website
    RWCM    refs/heads/deploy$ = @website-devs
    RW+C    refs/heads/deploy$ = content
    -       refs/heads/deploy$ = @all
    RW+CDM            = @website-devs
    option  deny-rules = 1
    ...
```

```sh
git add keydir/bob.pub conf/gitolite.conf
git commit -m "bob may deploy website"
git push
```

Only members of `@gitofish-admins` (the `gitolite-admin` repo) can change who may do what.

## Adding a site

A second site, `blog`, run by its own PHP pool as group `web-blog`:

1. **Create the group on the server first**, as your web stack does it. For example
   `sudo groupadd --system web-blog`, with a PHP-FPM pool running as a user of that group.
2. **Add the repo** to `conf/gitolite.conf`:

   ```text
   repo blog

       RWCM    refs/heads/deploy$ = @gitofish-admins
       RW+C    refs/heads/deploy$ = content
       -       refs/heads/deploy$ = @all
       RW+CDM            = @gitofish-admins
       option  deny-rules = 1

       config  uploadpack.allowAnySHA1InWant = true

       option  ENV.GTF_TREE           = /srv/gitofish/blog
       option  ENV.GTF_GITDIR         = /var/lib/gitofish/blog.git
       option  ENV.GTF_BRANCH         = deploy
       option  ENV.GTF_RUNTIME_GROUP  = web-blog
       option  ENV.GTF_REMOVE_DOT_GIT = false
   ```

3. **Push** `gitolite-admin`. gitolite creates the repo; gitofish adds the file owner to
   `web-blog` (see below).
4. **Point the web server** at `/srv/gitofish/blog`, as in the tutorial's
   [step 6](../tutorial.md#step-6-point-the-web-server-at-the-site).
5. **The first push** to `blog`'s deploy branch creates the site.

## Adding a repo used as a submodule

A repo that is only a submodule of a site, say `css` used by `website`, gets the same access rules
and the `config` line, but **no `GTF_*` options**: it has no tree of its own. Its files are deployed
as part of the site that uses it.

```text
repo css

    RWCM    refs/heads/deploy$ = @gitofish-admins
    RW+C    refs/heads/deploy$ = content
    -       refs/heads/deploy$ = @all
    RW+CDM            = @gitofish-admins
    option  deny-rules = 1

    config  uploadpack.allowAnySHA1InWant = true
```

Developers then add it with a relative URL, see [Submodules](../developers/submodules.md).

## The runtime group

When you push `gitolite-admin`, gitofish adds the file owner to each repo's runtime group, so that
it can give the tree to that group. Only groups allowed by `runtime_groups` in the installer
configuration are accepted (default: `www-data` and `web-*`), and never groups with root rights
(`sudo`, `disk`, `docker`, …), whatever the configuration says. A refused or missing group shows
up in the output of your `gitolite-admin` push, and the first push to the repo then fails.

## The deploy branch

`GTF_BRANCH` names it. Without it, the instance's default applies (`content.branch` of the
installation, `deploy` by default). The access rules must name the same branch.

gitofish also points the bare repo's `HEAD` at the deploy branch, so that a clone checks it out.

## Removing a repo

Remove it from `gitolite.conf`. gitofish doesn't delete anything: remove the tree, the git dir
(`GTF_GITDIR`) and its claim (`/var/lib/gitofish/claims/<repo>`) yourself, and the bare repo as
gitolite documents.
