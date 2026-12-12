# Tutorial: a basic site from scratch

This chapter takes you from a fresh server to a static website deployed with `git push`, one step
at a time. It uses the defaults everywhere. The other chapters explain each part in detail.

You need:

- **a server** running Debian or Ubuntu, reachable over ssh as a user who may run `sudo`. For a
  complete server set up by one command, on a virtual machine, see the
  [WordPress tutorial](tutorial-wordpress.md);
- **your machine**, with git, fish, python3 with PyYAML, Rust, and `musl-gcc` (Debian:
  `musl-tools`, Arch: `musl`);
- **an ssh key** of your own, for example `~/.ssh/id_ed25519.pub`.

In the examples, the server is `server.example.org`, your ssh user there is `admin`, and your
gitolite name will be `alice`.

## Step 1: prepare the server

Check that you can log in, and that sudo works without a password:

```sh
ssh admin@server.example.org sudo -n true && echo ok
```

If sudo asks for a password, allow it for this user, at least during the installation:

```sh
# on the server, as root
echo 'admin ALL=(ALL) NOPASSWD: ALL' > /etc/sudoers.d/admin
chmod 0440 /etc/sudoers.d/admin
```

Install the web server. It creates the group your site will run as, `www-data`, which must exist
before gitofish is installed:

```sh
ssh admin@server.example.org sudo apt-get install --yes nginx
```

## Step 2: build gitofish

On your machine, in the gitofish repository:

```sh
cargo build --release --target x86_64-unknown-linux-musl
```

(Run `rustup target add x86_64-unknown-linux-musl` first if Rust asks for it.)

## Step 3: write the configuration

Create `server.yml` next to the gitofish repository:

```yaml
server:
  host: admin@server.example.org

binary: gitofish/target/x86_64-unknown-linux-musl/release/gitofish

content:
  admins:
    - name: alice
      key:  ~/.ssh/id_ed25519.pub

  repos:
    - name:          website
      runtime_group: www-data
```

That is all a basic site needs. Every other setting has a default, see the
[full example](reference/installer-configuration.md#the-full-example).

## Step 4: install

```sh
gitofish/installer/gitofish-install.fish server.yml
```

The installer checks the configuration and your key first. Then it installs, on the server:
gitolite, the users `gitcontent` (hosts the repos) and `content` (owns the site's files), and
gitofish. It prints each step; it stops at the first error, with the reason.

## Step 5: check access

```sh
ssh gitcontent@server.example.org info
```

gitolite answers with the repos you may use:

```text
hello alice, this is gitcontent@server running gitolite3 v3.6.15-0-g782b05f on git 2.47.3

 R W	gitolite-admin
 R W	website
```

## Step 6: point the web server at the site

The site will be deployed to `/srv/gitofish/website`. On the server, as root, save this as
`/etc/nginx/sites-available/website`:

```nginx
# /etc/nginx/sites-available/website
server {
    listen      80;
    server_name server.example.org;
    root        /srv/gitofish/website;

    # The tree holds a .git file (it only names the git dir, which nginx can't read anyway).
    location ~ /\.git { deny all; }
}
```

Then enable it in place of the default site, still on the server:

```sh
sudo ln -s /etc/nginx/sites-available/website /etc/nginx/sites-enabled/
sudo rm /etc/nginx/sites-enabled/default
sudo systemctl reload nginx
```

Until the first deploy, the folder doesn't exist and nginx answers 404.

## Step 7: create the site

On your machine:

```sh
mkdir website && cd website
git init --initial-branch deploy
echo '<h1>Hello from gitofish</h1>' > index.html
git add index.html
git commit -m "first page"
```

## Step 8: deploy

```sh
git remote add live gitcontent@server.example.org:website
git push live deploy
```

Open `http://server.example.org/`: your page is live.

## Step 9: see gitofish watch the server

Change a file on the server by hand:

```sh
ssh admin@server.example.org "sudo -u content sh -c 'echo hacked >> /srv/gitofish/website/index.html'"
```

Change your page locally too, and try to push:

```sh
echo '<p>second version</p>' >> index.html
git commit -am "second version"
git push live deploy
```

The push is rejected (`fetch first`): gitofish committed the server's change first. Look at it:

```sh
git fetch live
git show live/deploy
```

The commit is called `SECURITY: New/Modified files appeared on server`, and shows `hacked`. Here
you would decide what to keep. Merge it: both sides changed the end of `index.html`, so git reports
a conflict. Keep your version, which drops `hacked`, and push:

```sh
git merge live/deploy                    # CONFLICT (content): Merge conflict in index.html
git checkout --ours index.html           # keep your version
git commit -am "remove the server change"
git push live deploy
```

The server has your version again, and the history shows what happened.

## Next

- A site that writes files (uploads, caches): [Permissions](developers/permissions.md#uploads).
- Another site, or another developer: [Repos and developers](admins/adding-a-repo.md).
- Shared code: [Submodules](developers/submodules.md).
- The server's `/etc` in git as well: [/etc in git](admins/etc.md). Decide before you install.
