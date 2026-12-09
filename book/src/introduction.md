# Introduction

gitofish deploys code to a server with `git push`.

You keep your website (or any other project) in git, as you already do. On the server, a
[gitolite](https://gitolite.com) instance hosts the repo. When you push to its **deploy branch**,
gitofish checks the new commit out into the folder the site is served from. A failed deploy
rejects your push, and the site stays as it was.

gitofish also watches the other direction. Anything that changes on the server, a file edited by
hand, an uploaded script, a defaced page, is **committed on the server** before your next git
operation. You see it with a `git fetch`, and you have to merge it before you can push again.
Nothing on the server changes without a trace in git.

What you get:

- **Deploys are pushes.** No FTP, no ssh sessions to copy files, no separate deploy tool.
- **Everything is versioned,** including what happened on the server.
- **Tampering shows up.** A changed PHP file is a commit you have to look at.
- **Several targets are several remotes.** Staging and production are two repos you push to.
- **Permissions travel with the code.** git doesn't store them; a small file in the repo,
  `.gitofish.yml`, does.
- **Least privilege.** Your push never runs anything as root on the server, and the web server
  can't read the history.

This book has two parts:

- [For developers](developers/first-deploy.md): pushing, server changes, submodules, permissions,
  and what the error messages mean.
- [For administrators](admins/installing.md): installing gitofish on a server, adding repos, how the
  server is laid out, and troubleshooting.

Start with [How gitofish works](how-it-works.md): it is short, and everything else builds on it.
To try gitofish, follow the [tutorial](tutorial.md): from a fresh server to a deployed site.
