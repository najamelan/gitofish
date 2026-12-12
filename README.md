# gitofish

[![standard-readme compliant](https://img.shields.io/badge/readme%20style-standard-brightgreen.svg?style=flat-square)](https://github.com/RichardLitt/standard-readme)
[![ci](https://github.com/najamelan/gitofish/actions/workflows/ci.yml/badge.svg?branch=dev)](https://github.com/najamelan/gitofish/actions/workflows/ci.yml)


> Deploy to your server with git push

Gitofish is a system which allows deploying code to servers through git push. This tackles 2 challenges:
- you need a git server (solved by using [gitolite](https://gitolite.com)).
- git does not save all metadata, notably permissions (solved by a `.gitofish.yml` file in your repo, applied on the server
  after every checkout).

Gitofish has two components:
- an installer. You write a configuration file on your machine, and it sets up gitolite, the user accounts and gitofish
  on the server, over ssh.
- the gitofish binary, which gitolite runs on every git operation on a managed repository.

The main advantages of this system are:
- most developers already use git as a version control system. This allows to just have a deploy branch in your repository
  and push to that in order to deploy your code.
- you configure/program everything conveniently on your developer machine and push rather than having to manage a server
  with ftp.
- git has good support for multiple remotes, so you can easily test staging and production separately from the same repo.
- Everything is versioned. Compared to the temptation of going into a server with ssh and modifying some configuration files
  without leaving a clear trace, since everything is in git, there will be a clear trace of all modifications to the server.
- detect (malicious) changes to server files. The server will never do merges. That is when you want to push code out,
  it will first commit all changes on the server and oblige you to fetch and merge them. It only does fast forward merges.
  This way if some hacker changed your php files, you will notice. You can verify any time with a
  fetch or you will be forced to deal with it on a push.
- a failed deploy rejects your push, and the server stays exactly as it was.

`/etc` can be managed the same way, as a separate module: clone it, change a file, push, and it is live with its owner
and mode; changes on the server and package installs come back to you as commits. Home directories are planned.

How does it compare to [git-deploy](https://github.com/git-deploy/git-deploy)? Well, the docs there say:

> One thing it definitely doesn't do is worry about how your code gets copied around to your production servers, that's completely up to you.

Gitofish implements that part, and can probably be used with `git-deploy` if you need to manage deployments between several users.
I usually manage my servers alone, so I haven't played around with `git-deploy`.

## Table of Contents

- [Documentation](#documentation)
- [Install](#install)
- [Architecture](#architecture)
- [Contributing](#contributing)
   - [Testing](#testing)
   - [Code of Conduct](#code-of-conduct)
- [License](#license)


## Documentation

The user guide is an [mdbook](https://rust-lang.github.io/mdBook/): **[read it online](https://najamelan.github.io/gitofish/)**,
published with each release. The source is in [`book/`](book/src/SUMMARY.md): read it here on GitHub for the
development version, or build it and open `book/html/index.html`:

```sh
mdbook build book
```

Where to start:

- [How gitofish works](book/src/how-it-works.md): the pieces and what happens on a push, in two pages.
- [Tutorial: a basic site from scratch](book/src/tutorial.md): from a fresh server to a site in your browser, step by step.
- For developers: [your first deploy](book/src/developers/first-deploy.md),
  [changes on the server](book/src/developers/server-changes.md), [submodules](book/src/developers/submodules.md),
  [permissions](book/src/developers/permissions.md), [error messages](book/src/developers/errors.md).
- For administrators: [installing](book/src/admins/installing.md),
  [repos and developers](book/src/admins/adding-a-repo.md), [the server](book/src/admins/the-server.md),
  [/etc in git](book/src/admins/etc.md), [troubleshooting](book/src/admins/troubleshooting.md).

The tutorial and the gitolite-admin examples are run on a test VM, as written (see [Testing](#testing)).


## Install

gitofish is not a library: it is installed on a server, from your machine. In short:

1. build the server binary: `cargo build --release --target x86_64-unknown-linux-musl`;
2. write a configuration file: [`installer/example.yml`](installer/example.yml) documents every key;
3. run `installer/gitofish-install.fish <config.yml>`.

The server needs Debian/Ubuntu (tested) or a `dnf` distribution, and an ssh user with sudo. See
[Installing](book/src/admins/installing.md), or follow the [tutorial](book/src/tutorial.md).

Please check out the [changelog](CHANGELOG.md) when upgrading.


## Architecture

In short (the book explains it in [How gitofish works](book/src/how-it-works.md) and [The server](book/src/admins/the-server.md)):

- a **hosting user** (`gitcontent`) runs gitolite and holds the bare repositories you push to. You manage it through
  `gitolite-admin`, as any gitolite server: repositories, developers, access rights.
- a **file owner** (`content`) owns the checked out files (the tree) and their history, which is kept outside the tree,
  out of reach of the web server. It can't log in and has no root command.
- the web server reads the tree through a group (`www-data`, or one group per site).

gitolite runs the gitofish binary as the file owner on every git operation on a managed repository. Repositories without
gitofish options are left alone: you just have a standard gitolite server.

1. Before any fetch or push, gitofish commits whatever changed in the tree, and pushes that to the deploy branch.
2. On a push, before the deploy branch moves, it checks the new commit out into the tree, submodules included, and
   applies the permissions of `.gitofish.yml`. If that fails, the tree is restored and the push is rejected.

Developers cannot rewind or delete the deploy branch. The file owner can, so that the deploy branch always shows exactly
the files on the server.

The design and its reasons are in the specification, [`spec/`](spec/).


## Contributing

Please check out the [contribution guidelines](CONTRIBUTING.md).


### Testing

GitHub Actions runs `cargo test`, clippy, the docs, the static build, `cargo deny` and the book on every push; the VM
tests need VirtualBox and run locally:

- `cargo test`: the unit and integration tests, against local repositories.
- `ci/vm.fish test-push`: the push flow on a test VM (Vagrant), through real ssh and gitolite.
- `ci/vm.fish test-e2e`: the release check: a fresh install with the real binary, then every VM test.
- `ci/vm.fish test-tutorial`: the book's tutorial and gitolite-admin examples, run as written on a fresh VM.

See [`spec/04-test-environment.md`](spec/04-test-environment.md).

### Code of conduct

Any of the behaviors described in [point 4 "Unacceptable Behavior" of the Citizens Code of Conduct](https://github.com/stumpsyn/policies/blob/master/citizen_code_of_conduct.md#4-unacceptable-behavior) are not welcome here and might get you banned. If anyone, including maintainers and moderators of the project, fail to respect these/your limits, you are entitled to call them out.

## License

[Unlicence](https://unlicense.org/)

