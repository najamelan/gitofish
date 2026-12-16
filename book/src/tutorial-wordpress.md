# Tutorial: a WordPress blog with Vagrant

This chapter sets up a complete WordPress server on a virtual machine: nginx, PHP-FPM, MariaDB and
gitofish, with one command. Then you clone the blog's repo, add WordPress, your theme and your plugins,
and push. To make the VM with OpenTofu and libvirt in place of Vagrant and VirtualBox, see [the OpenTofu
tutorial](tutorial-wordpress-tofu.md).

Nothing is configured by hand on the server. `vagrant up` runs the scripts in
[`examples/wordpress/`](https://github.com/najamelan/gitofish/tree/dev/examples/wordpress), and you can
run them again on a fresh VM at any time. After that, the server's configuration lives in git, like the
blog:

- the **blog** is a repo of the content module: a push deploys it;
- **nginx's and PHP's configuration** is in the `/etc` repo of the [etc module](admins/etc.md): a push
  checks it (`nginx -t`), deploys it and reloads the services.

You need:

- [Vagrant](https://developer.hashicorp.com/vagrant) and VirtualBox;
- the gitofish repository, and what [building it](admins/installing.md) needs: Rust with the
  `x86_64-unknown-linux-musl` target, `musl-gcc`, fish, python3 with PyYAML;
- **an ssh key** of your own, for example `~/.ssh/id_ed25519.pub`.

## What is in the example

| File | What it does |
|---|---|
| `Vagrantfile` | the VM: Debian stable, the web server's ports forwarded to your machine |
| `provision.fish` | runs on the VM, as root: installs nginx, PHP-FPM, MariaDB and certbot, creates the site's group `web-blog`, PHP's user `php-blog` and the database, writes the site's nginx and PHP configuration, hardens PHP and the server |
| `etc/` | that configuration, for any site: the nginx site, the PHP pool (named after the repo when they are written), and the hardening of PHP, nginx, sshd, MariaDB and the firewall |
| `server.yml` | gitofish's installer configuration: the repo `blog`, the etc module, you as admin |
| `install.fish` | runs on your machine after the VM is provisioned: builds gitofish and runs its installer |
| `ssh.fish` | writes the VM's ssh settings, for `install.fish` |
| `blog/` | the files your blog repo starts with: `wp-config.php`, `.gitignore`, `.gitofish.yml` |

gitofish gives the blog's files to the group `web-blog`: no other site on the server can read them. PHP
runs as `php-blog`, a user of its own in that group, which reads the site and writes its uploads; nginx
is in the group too, to serve the static files. The database password and WordPress's keys are in
`/etc/wordpress/blog.php`, which only `php-blog` can read, not nginx. The blog's `wp-config.php`
includes it (the PHP pool gives its path), so there is no secret in the blog's repo.

`provision.fish` also hardens PHP, for every site on the server:

- a systemd sandbox for PHP-FPM: `/usr`, `/boot` and `/etc` read-only, its own `/tmp`, no home
  folders or devices, no new privileges (`/etc/systemd/system/php*-fpm.service.d/hardening.conf`);
- only the extensions WordPress uses: the others, `ffi` first, are off for PHP-FPM, with `phpdismod`.
  The command line PHP keeps them, for WP-CLI;
- no functions that run programs (`exec`, `proc_open`, …) or show PHP's setup, no files from URLs,
  strict session cookies (`/etc/php/*/fpm/conf.d/99-hardening.ini`), and each pool's `open_basedir`
  limited to its site, its secrets and `/tmp`;
- Debian's unused `www` pool is gone.

And the server:

- a firewall (`/etc/nftables.conf`): only ssh, HTTP and HTTPS come in;
- sshd: keys only, and no root login (the VM's admin user has sudo). Its port is `server.sshd_port` in
  `server.yml`, 22 if not set: OpenTofu sets the VM up with it, and the firewall opens it;
- nginx: nothing for requests by IP address or another name (a catch-all
  server), security headers, `xmlrpc.php` refused, WordPress's login limited to 10 tries a minute from
  one address, and its `readme.html`, `license.txt`, dotfiles and stray backups or dumps refused;
- MariaDB: no TCP port, only its socket. And it stays up when memory runs short: the kernel kills PHP's
  workers before it, and systemd tries a failed start again. On a small server, a burst of requests can
  fill the memory with PHP workers; the database is then what dies, and the site shows "Error
  establishing a database connection" until someone restarts it;
- a swap file of 1 GiB, if there is no swap;
- Debian's security updates, every day (`unattended-upgrades`).
- log rotation (`logrotate`): nginx's and PHP-FPM's logs are files, which Debian's cloud images
  don't rotate on their own. The rest goes to the journal, which keeps itself to 10% of the disk.

It is sized for a small server, 512 MB of memory, where a blog runs at some 150 MB:

- nginx's page cache (`/etc/nginx/conf.d/cache.conf`): a visitor who isn't logged in gets a page PHP
  made at most 10 minutes ago, without PHP or the database. Logged in, and for the admin, the login
  and the REST API, PHP answers every time. When the database is down, visitors still get the pages
  as they were. A post you change shows to visitors within 10 minutes (the file says how to empty
  the cache). The `X-Cache` header says what it did: `HIT`, `MISS`, `BYPASS`;
- at most 4 PHP workers: more requests wait their turn, instead of filling the memory;
- MariaDB's caches sized for a blog's few MB (`/etc/mysql/mariadb.conf.d/99-memory.cnf`): raise them
  for a large database;
- a watchdog (`site-watchdog.timer`): every 5 minutes it asks for the home page through PHP and the
  database. After 3 failures in a row it restarts MariaDB, PHP-FPM and nginx; after 6 it reboots the
  server, but not in the 30 minutes after a boot, and at most once a day. `journalctl -u
  site-watchdog` says what it did. It doesn't tell you: a check from outside does that (your
  provider's uptime checks, say).

On a VM of 512 MB, 500 requests for pages that weren't cached, 50 at a time, all came back, in 2
seconds each: memory stayed under 190 MB. From the cache, it answered 9000 requests a second.

Each file says why, with its sources. A plugin that runs programs, or needs another extension, needs a
change there: in the etc repo, once gitofish is installed (see [step 6](#step-6-nginx-and-php)). So
does a site that needs XML-RPC (the mobile apps, Jetpack).

The same file gives the site's address on that server, WordPress's `WP_HOME`: `http://localhost:8080`
on the VM, `https://blog.example.org` with HTTPS. So the blog's repo is the same on every server. To
change it, edit the file in the etc repo (see [step 6](#step-6-nginx-and-php)): if Vagrant forwarded
another port, say.

These names come from `server.yml`: the repo's name (`blog`) names the nginx site, the PHP pool, the
database and its secrets file, and PHP's user, `php-blog`; the repo's `runtime_group` (`web-blog`) is
the site's group, created if missing. The tutorial uses the example's names: if you change them, change them in the
commands too.

## Step 1: your name and key

Edit `examples/wordpress/server.yml`:

```yaml
server:
  host_name: blog.example.org      # your site's name

content:
  admins: &admins
    - name: alice                  # your gitolite name
      key:  ~/.ssh/id_ed25519.pub  # your ssh public key
```

The private key must be next to the public one: `~/.ssh/id_ed25519`.

Then put this line at the top of `~/.ssh/config`, before any `Host` line:

```text
Include ~/.config/gitofish/ssh/*
```

Nothing is there yet, and ssh skips the line until there is. `vagrant up` writes the file
`~/.config/gitofish/ssh/blog-vm`: Vagrant's settings for the VM, under the name `server.host` gives
(`blog-vm`), with your key next to Vagrant's own. Vagrant's logs you in to manage the VM, yours lets you
use gitolite. It also says `ProxyCommand none`: the VM is on your machine, so a proxy you set for other
hosts, under `Host *`, must not apply to it. ssh takes the first value it reads for a setting, which is
why the line goes at the top.

The installer, git and ssh all reach the VM through it, as `blog-vm`. A new VM may get another port:
`vagrant up` writes the file again each time.

HTTPS is off: on a VM on your machine, it can't work (see [step 7](#step-7-https)).

## Step 2: the server

```sh
cd examples/wordpress
vagrant up
```

The first time takes a few minutes: Vagrant downloads the Debian image, `provision.fish` installs the
packages, then `install.fish` builds gitofish and installs it. If ssh doesn't find `blog-vm`, it stops
and shows the `Include` line to add: add it, then run `vagrant provision`. Check:

```sh
ssh gitcontent@blog-vm info
```

The web server's ports are forwarded to `localhost:8080` (HTTP) and `localhost:8443` (HTTPS). If a
port is taken on your machine, Vagrant picks another one:

```sh
vagrant port
```

`vagrant ssh` works too, for a look around. You don't need it: what you change, you change in git.

## Step 3: the blog

In a folder of your own, outside the gitofish repository, clone the blog's repo, still empty, and add
WordPress as a second remote:

```sh
cd ~
git clone gitcontent@blog-vm:blog
cd blog
git remote add wordpress https://github.com/WordPress/WordPress.git
```

Then take one WordPress release, as a commit of your own on a branch named `wordpress`, and start the
blog's `deploy` branch from it:

```sh
git fetch --depth 1 --no-tags wordpress tag 7.2
git branch wordpress $( git commit-tree -m "WordPress 7.2" 7.2^{tree} )
git switch --create deploy wordpress
```

`7.2` is a WordPress release: use the latest one ([the tags](https://github.com/WordPress/WordPress/tags)).

WordPress's own history has some 55,000 commits. You don't need it, and the server doesn't either:

- `--depth 1` fetches only the release's last commit;
- `git commit-tree` makes a commit with exactly that release's files, and no link to WordPress's
  history. It prints the new commit, and `git branch` names it `wordpress`.

So your blog's history starts with WordPress 7.2, in one commit. The `wordpress` branch is WordPress as
you take it, one commit per release; `deploy` is your blog: WordPress, and your own files.

(`$( … )` works in fish, bash and zsh. The fetch marks your repo as shallow, in `.git/shallow`: that is
harmless, nothing you push depends on WordPress's commits.)

Add the example's files, and the uploads folder:

```sh
cp -r ~/gitofish/examples/wordpress/blog/. .
mkdir -p wp-content/uploads
touch wp-content/uploads/.keep
git add .
git commit -m "the blog"
git push origin deploy
```

(Adjust `~/gitofish` to where you cloned gitofish.)

- **`.gitignore`** keeps uploads out of git: they are the site's data, written on the server.
- **`.gitofish.yml`** lets PHP write to `wp-content/uploads` (`2770`), and keeps gitofish quiet about
  new uploads.
- **`wp-config.php`** reads the secrets and the address on the server, and sets `DISALLOW_FILE_MODS`:
  WordPress doesn't install or update anything on the server. You do that in git.

Open `http://localhost:8080/`: WordPress asks for the site's name and its first user. The database is
already set up.

## Step 4: updates

A new WordPress release, 7.3 here: add it to the `wordpress` branch, as a commit whose parent is the
release you had, then merge that branch into `deploy`:

```sh
git fetch --depth 1 --no-tags wordpress tag 7.3
git branch --force wordpress $( git commit-tree -p wordpress -m "WordPress 7.3" 7.3^{tree} )
git merge wordpress
git push origin deploy
```

The merge compares WordPress 7.2 with 7.3, and applies what changed to your blog: files WordPress
changed, added or removed. Keep these four commands at hand: they are the same at each update, with the
new release's number in place of `7.3`, three times.

Your own files don't conflict with WordPress's: WordPress ships `wp-config-sample.php`, never
`wp-config.php`.

WordPress can't update itself here: PHP can't write its files, only the uploads. That keeps an attacker
who gets PHP to run code from changing the site, but its updates are yours: watch for releases (the
dashboard says when one is out, and so does [WordPress's news](https://wordpress.org/news/)), and update
the plugins and the theme the same way, through their repos.

## Step 5: a theme and plugins

Each one is a repo on the server, used as a [submodule](developers/submodules.md). Your administrator
(you) creates the repos in `gitolite-admin`, as [a repo used as a
submodule](admins/adding-a-repo.md#adding-a-repo-used-as-a-submodule): `blog-theme`, say. Then push your
theme to it, and add it to the blog:

```sh
git submodule add -b deploy ../blog-theme wp-content/themes/blog-theme
git commit -m "our theme"
git push origin deploy
```

A plugin from wordpress.org works the same way: create a repo for it, push the plugin's code into it
(from its own git repository, or from the release archive), and add it as a submodule under
`wp-content/plugins/`. Its updates come with `git pull` in the submodule, then a commit of the blog.

## Step 6: nginx and PHP

The configuration `provision.fish` wrote is in the `/etc` repo now. Clone it into a folder only you can
read: it holds the server's secrets, the database password included.

```sh
cd ~
umask 077
git clone gitetc@blog-vm:etc blog-etc
```

The blog's files are `nginx/sites-available/blog` and `php/8.4/fpm/pool.d/blog.conf`. Change one,
commit, push: gitofish checks nginx's configuration first, and refuses the push if `nginx -t` fails:

```text
gitofish: … the check of on_deploy 'nginx' failed (nginx -t): … directive "client_max_body_size" is
not terminated by ";" in /etc/nginx/sites-enabled/blog:28
```

Otherwise it deploys the files, and reloads nginx or PHP-FPM. See [`/etc` in git](admins/etc.md).

## Step 7: HTTPS

A certificate from Let's Encrypt needs a server the internet reaches, under its name: Let's Encrypt
checks that you control `blog.example.org` by fetching a file from it, on port 80. A VirtualBox VM on
your machine can't be reached that way, so this step is for when the example runs on a server with a
public name.

**On a new server:** set your email address at the top of the `Vagrantfile`, before `vagrant up`:

```ruby
LETSENCRYPT_EMAIL = "you@example.org"
```

`provision.fish` then gets the certificate with certbot, and writes the HTTPS version of the nginx site
(`etc/nginx/sites-available/blog-https` in the example) in place of the HTTP one. If certbot fails, the
provisioning stops with its message, before gitofish is installed: fix the cause (the name doesn't
point at the server yet, port 80 is closed), and run `vagrant provision`.

**On a server already set up:** the configuration is the etc repo's now, so `vagrant provision` doesn't
change it. Get the certificate by hand, as root:

```sh
ssh blog-vm sudo certbot certonly --webroot -w /var/www/letsencrypt -d blog.example.org --deploy-hook "systemctl reload nginx" --agree-tos -m you@example.org
```

The nginx site already serves certbot's challenges from `/var/www/letsencrypt`. certbot renews the
certificate on its own, and reloads nginx then.

The certificate appears in `/etc/letsencrypt`: fetch the etc repo, and merge the `SECURITY` commit that
records it. Its private key stays out of git: gitofish's installer ignores Let's Encrypt's keys, like
the server's own. Then add HTTPS to `nginx/sites-available/blog`. In place of the `server` block's
first lines:

```nginx
server {
    listen      80;
    listen      [::]:80;
    server_name blog.example.org;

    location ^~ /.well-known/acme-challenge/ { root /var/www/letsencrypt; }
    location / { return 301 https://$host$request_uri; }
}

server {
    listen      443 ssl;
    listen      [::]:443 ssl;
    http2       on;
    server_name blog.example.org;

    ssl_certificate     /etc/letsencrypt/live/blog.example.org/fullchain.pem;
    ssl_certificate_key /etc/letsencrypt/live/blog.example.org/privkey.pem;
```

The rest of the block stays as it is. Commit and push. Each renewal shows up as a `SECURITY` commit in
the etc repo: it is a change on the server, like any other.

## Starting over

```sh
vagrant destroy --force
vagrant up
```

A new VM, set up the same way. Push the blog again (`git push origin deploy`): the server's repo is
empty, so the push is its first deploy. The etc repo is the new server's own, with a new history: to
have a change of yours in every new server, put it in the example's `etc/` too.
