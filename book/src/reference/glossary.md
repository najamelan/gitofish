# Glossary

**bare repo**
: The repo on the server you push to and fetch from, hosted by gitolite.

**claim**
: The record of where a repo is checked out: as a site, or as a submodule of one. A repo has one
  claim at most.

**deploy branch**
: The one branch of a repo that gitofish deploys. `deploy` by default.

**file owner**
: The user that owns the trees and git dirs and runs gitofish: `content` by default.

**git dir**
: The `.git` folder of a tree, kept outside it (`/var/lib/gitofish/<repo>.git`), where the runtime
  user can't read it.

**hosting user**
: The user that runs gitolite and owns the bare repos: `gitcontent` by default. Developers ssh in
  as this user.

**runtime group, runtime user**
: The group, and the user, that runs your site: the web server or a PHP pool. It reads the tree.

**server commit**
: A commit gitofish makes on the server, recording changes in the tree:
  `SECURITY: New/Modified files appeared on server`.

**tree**
: The folder a repo is deployed to and served from.
