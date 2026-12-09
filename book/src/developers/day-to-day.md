# Day to day

## Deploying

Commit, push the deploy branch:

```sh
git push live deploy
```

When the push succeeds, the new version is live. When it fails, nothing changed on the server: see
[Error messages](errors.md).

Pushes must be **fast-forwards**: you can't rewind the deploy branch (`git push --force`) or delete
it. To undo a deploy, commit the undo (`git revert`) and push that.

## Checking the server

```sh
git fetch live
git log live/deploy
```

A fetch first records anything that changed on the server. If the newest commit is called
`SECURITY: New/Modified files appeared on server`, someone changed files there: see
[Changes on the server](server-changes.md).

## Staging and production

Use two repos, for example `website-staging` and `website`, as two remotes:

```sh
git remote add staging gitcontent@server.example.org:website-staging
git remote add live    gitcontent@server.example.org:website
git push staging deploy
git push live    deploy
```

## Other branches

You may push other branches to the same repo, as a backup or to share work. gitofish only deploys
the deploy branch.

## Waiting

Only one git operation runs on a repo at a time. If someone else is pushing, your push or fetch
waits and tells you:

```text
gitofish: waiting for another operation on 'website' to finish (transaction 12345)
```
