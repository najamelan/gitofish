# Contributing

This repository accepts contributions. Ideas, questions, feature requests and bug reports can be filed through Github issues.

Pull Requests are welcome on Github. By committing pull requests, you accept that your code might be modified and reformatted to fit the project coding style or to improve the implementation. Contributed code is considered licensed under the same license as the rest of the project unless explicitly agreed otherwise. See the `LICENCE` file.

Please discuss what you want to see modified before filing a pull request if you don't want to be doing work that might be rejected.


## Code formatting

I understand my code formatting style is quite uncommon, but it is deliberate and helps readability for me. Unfortunately, it cannot be achieved with automated tools like `rustfmt`. **Feel free to contribute code formatted however you are comfortable writing it**. I am happy to reformat during the review process. If you are uncomfortable reading my code, I suggest running `rustfmt` on the entire source tree or set your line-height to 1.2 instead of the common 1.5, which will make it look a lot less over the top.


## Tests

GitHub Actions (`.github/workflows/ci.yml`) runs on every push and pull request: `cargo test`, clippy
and the docs without warnings, the static musl build, `cargo deny check`, and checks that the fish
scripts parse, `config.py` compiles and the book builds.

The end-to-end tests need a VirtualBox VM, which GitHub's runners can't provide: run them locally
before a pull request that touches the installer, the gitolite side or the etc module:

```sh
ci/vm.fish test-e2e         # install, push flow, the etc module, running the installer again
ci/vm.fish test-tutorial    # the book's tutorial, as written
```

The book is published on GitHub Pages by `.github/workflows/book.yml` when a release is tagged.


## Unsafe code

gitofish runs as root in the etc module: the crate denies `unsafe` code (`#![ deny( unsafe_code ) ]`
in `src/lib.rs` and `src/main.rs`). There are two exceptions, each allowed with
`#[ allow( unsafe_code ) ]` on its one block, and both for the same reason: libgit2 keeps a setting in a
global variable of its C code, without a lock, and git2 marks the function that changes it `unsafe`. The
caller must make sure that no other thread uses libgit2 at the same time. gitofish changes both settings
first thing in `main`, before it starts a thread or opens a repo.

| Where | What | Why it can't be avoided |
|---|---|---|
| `isolate_from_git_config` in `src/lib.rs` | `git2::opts::set_search_path`: libgit2 reads no git configuration but the repos' own | libgit2 reads `/etc/gitconfig` and the user's configuration otherwise. Its environment variables only work for repos opened "from the environment", which takes `GIT_DIR` and more from it too, and setting variables is `unsafe` as well |
| `register` in `src/transport.rs` | `git2::transport::register`: the `gitofish://` transport that reaches gitolite through the remote wrapper | libgit2 takes a custom transport only through this global registry. The other way is the git command line instead of libgit2 for every fetch and push |

The comment above each function says in detail why the promise holds, in `main` and in the tests.

Please don't add `unsafe` code without discussing it first. If a dependency offers only an `unsafe`
function, prefer another way. If there is none, document the block the same way: what the function
changes, why it is `unsafe`, why the call is safe here, and why there is no alternative.


# git workflow

Please file PR's against the `dev` branch, don't forget to update the documentation.
