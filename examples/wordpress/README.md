# A WordPress server with gitofish

`vagrant up` sets up a WordPress server on a VirtualBox VM: nginx, PHP-FPM, MariaDB and gitofish, with
the site's nginx and PHP configuration in the `/etc` repo of gitofish's etc module. You then clone the
blog's repo, add WordPress, your theme and your plugins, and push.

Set your host name and ssh key in `server.yml` first, and put `Include ~/.config/gitofish/ssh/blog-vm`
at the top of `~/.ssh/config`: `vagrant up` writes that file, and everything reaches the VM through it,
as `blog-vm`. The walk-through is in the gitofish book: "Tutorial: a WordPress blog with Vagrant"
(`book/src/tutorial-wordpress.md`).
