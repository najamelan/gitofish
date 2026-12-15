#!/usr/bin/fish
#
# Sets a Debian server up for the blog, as root: what gitofish needs to exist before it is installed.
# Run by Vagrant (see Vagrantfile) or tofu/local/up.fish, with what server.yml says; on another server,
# the same as root, with the files of etc/ in /tmp/gitofish-example-etc:
#
#   provision.fish <host name> <repo> <runtime group> <tree> <site address> [<email for Let's Encrypt>]
#
# The repo's name names the nginx site, the PHP pool, the database and its secrets. PHP runs as
# php-<repo>, a user of its own in the runtime group, both created if missing. The site's address is how
# browsers reach it, http://localhost:8080 on a VM of your machine: WordPress's WP_HOME, in the secrets
# file.
#
# PHP is hardened: a user of its own, a systemd sandbox, only the extensions WordPress needs, and no
# functions that run programs. See etc/php/fpm/conf.d/99-hardening.ini and
# etc/systemd/php-fpm.service.d/hardening.conf.
#
# With an email address, the site gets a certificate from Let's Encrypt and is served over HTTPS. That
# needs <host name> to point at this server, reachable from the internet on port 80: not a VM on your
# machine.
#
# Safe to run again: what exists is left alone. Once gitofish is installed, the etc repo manages the
# configuration it writes, so it never writes it again.
#
set --global host_name $argv[1]
set --global site      $argv[2]
set --global group     $argv[3]
set --global tree      $argv[4]
set --local  url       ( string trim --right --chars / -- $argv[5] )
set --local  email     $argv[6]
set --local  files     /tmp/gitofish-example-etc

if test -z "$host_name" -o -z "$site" -o -z "$group" -o -z "$tree" -o -z "$url"
	echo "usage: provision.fish <host name> <repo> <runtime group> <tree> <site address> [<email for Let's Encrypt>]" >&2
	exit 2
end

# The database's name and user: MariaDB's identifiers, without the dots and dashes a repo name may have.
#
set --local db ( string replace --all --regex '[^A-Za-z0-9_]' '_' -- $site )

# PHP's user: a system user name, at most 32 characters.
#
set --global php_user ( string lower -- php-$site | string replace --all --regex '[^a-z0-9_-]' '-' | string sub --length 32 )

function die; echo "provision: $argv" >&2; exit 1; end


# ---- Packages -----------------------------------------------------------------------------------------
#
set --export DEBIAN_FRONTEND noninteractive

apt-get -q update > /dev/null                                                       ; or die "apt-get update"

apt-get -q -y install nginx mariadb-server certbot php-fpm php-mysql php-curl php-gd php-intl \
	php-mbstring php-xml php-zip > /dev/null                                            ; or die "apt-get install"


# ---- The site's users and group ---------------------------------------------------------------------
#
# gitofish gives the site's files to the runtime group. PHP runs as php-<repo>, a user with a group of its
# own: it is in the runtime group, to read the site and write its uploads, and its own group alone reads
# the site's secrets. nginx joins the runtime group, to serve the static files, but can't read the
# secrets.
#
getent group $group > /dev/null; or groupadd --system $group                        ; or die "groupadd $group"

if not id -u $php_user > /dev/null 2>&1
	useradd --system --user-group --home-dir /nonexistent --shell /usr/sbin/nologin $php_user
	or die "useradd $php_user"
end

usermod --append --groups $group $php_user                                          ; or die "usermod $php_user"
usermod --append --groups $group www-data                                           ; or die "usermod www-data"


# ---- The database, and WordPress's secrets ----------------------------------------------------------
#
# The database password and WordPress's keys live in /etc/wordpress/<repo>.php, readable by PHP's user
# alone: the site's wp-config.php includes it (the PHP pool names it), so no secret is in the site's
# repo. The etc repo tracks it: keep its clones private. It also has what differs from one server to the
# next: the site's address, WP_HOME. Then the same repo runs on a VM of your machine and live.
#
set --local secrets /etc/wordpress/$site.php

if not test -e $secrets

	function random --argument-names bytes
		head --bytes $bytes /dev/urandom | base64 --wrap 0 | string replace --all --regex '[+/=]' ''
	end

	set --local lines \
		"<?php" \
		"// The site's secrets, written by the gitofish WordPress example. Included by wp-config.php." \
		"" \
		"define( 'DB_NAME'    , '$db' );" \
		"define( 'DB_USER'    , '$db' );" \
		"define( 'DB_PASSWORD', '"( random 24 )"' );" \
		"define( 'DB_HOST'    , 'localhost' );" \
		"" \
		"// The site's address on this server, without a / at the end." \
		"define( 'WP_HOME', '$url' );" \
		""

	for key in AUTH_KEY SECURE_AUTH_KEY LOGGED_IN_KEY NONCE_KEY AUTH_SALT SECURE_AUTH_SALT LOGGED_IN_SALT NONCE_SALT
		set --append lines "define( '$key', '"( random 48 )"' );"
	end

	# Traversable, not listable: each site's PHP reads its own file.
	#
	install --directory --mode 0751 --owner root --group root /etc/wordpress       ; or die "mkdir /etc/wordpress"

	# Created with its mode: never readable by others, not even for a moment.
	#
	umask 0027
	printf '%s\n' $lines > $secrets                                                 ; or die "writing $secrets"
	chgrp $php_user $secrets                                                        ; or die "chgrp $secrets"
	chmod 0640 $secrets                                                             ; or die "chmod $secrets"
	umask 0022
end


set --local password ( string match --regex --groups-only "'DB_PASSWORD', '([^']+)'" < $secrets )

test -n "$password"; or die "no DB_PASSWORD in $secrets"

printf '%s\n' \
	"CREATE DATABASE IF NOT EXISTS `$db`;" \
	"CREATE USER IF NOT EXISTS '$db'@'localhost' IDENTIFIED BY '$password';" \
	"ALTER USER '$db'@'localhost' IDENTIFIED BY '$password';" \
	"GRANT ALL PRIVILEGES ON `$db`.* TO '$db'@'localhost';" \
	| mariadb                                                                       ; or die "creating the database"


# ---- The site's nginx and PHP configuration ---------------------------------------------------------
#
# This script's until gitofish is installed: written at every run until then. Then it is the etc repo's:
# change it there, push, and gitofish checks and reloads.
#
function put --argument-names source target

	# Through a new file: a failure leaves no half-written one, that the next run would keep.
	#
	# (`string replace` fails when there is nothing to replace: check what it wrote instead.)
	#
	string replace --all '@HOST_NAME@' $host_name < $source \
		| string replace --all '@SITE@' $site               \
		| string replace --all '@GROUP@' $group             \
		| string replace --all '@PHP_USER@' $php_user       \
		| string replace --all '@PHP_VERSION@' $php_version \
		| string replace --all '@TREE@' $tree > $target.new
	test -s $target.new                                                             ; or die "writing $target"
	chmod 0644 $target.new                                                          ; or die "chmod $target"
	mv $target.new $target                                                          ; or die "writing $target"
	echo "provision: wrote $target"
end


set --local php ( path dirname /etc/php/*/fpm/pool.d )[1]

test -d "$php"; or die "PHP-FPM has no /etc/php/<version>/fpm/pool.d"

set --global php_version ( path basename ( path dirname $php ) )
set --local  php_fpm     php$php_version-fpm

# Let's Encrypt's challenges: see the nginx site.
#
install --directory --mode 0755 /var/www/letsencrypt                               ; or die "mkdir /var/www/letsencrypt"

function restart_nginx
	nginx -t 2> /dev/null; or begin; nginx -t; die "nginx -t"; end

	# A restart, so that nginx's workers get their new group.
	#
	systemctl restart nginx                                                        ; or die "restarting nginx"
end


set --local nginx_site /etc/nginx/sites-available/$site

if not test -e /etc/gitofish

	put $files/nginx/sites-available/site $nginx_site
	put $files/php/fpm/pool.d/site.conf   $php/pool.d/$site.conf

	# PHP's hardening: see the files. Debian's www pool goes: nothing uses it, and it would be another
	# listener, as www-data. The extensions WordPress doesn't need are off for FPM (phpdismod records it
	# in /var/lib/php, so that package upgrades leave them off); the command line PHP keeps them.
	#
	put $files/php/fpm/conf.d/99-hardening.ini $php/conf.d/99-hardening.ini

	install --directory --mode 0755 /etc/systemd/system/$php_fpm.service.d         ; or die "mkdir $php_fpm.service.d"
	put $files/systemd/php-fpm.service.d/hardening.conf /etc/systemd/system/$php_fpm.service.d/hardening.conf

	rm -f $php/pool.d/www.conf                                                      ; or die "removing the www pool"

	set --local unused ffi ftp sockets posix shmop sysvmsg sysvsem sysvshm calendar gettext xsl readline \
		pdo_mysql pdo phar imagick

	for module in $unused
		test -e $php/../mods-available/$module.ini; or continue
		phpdismod -v $php_version -s fpm $module                                    ; or die "phpdismod $module"
	end

	# The site in place of nginx's default one, which would answer any name first.
	#
	ln -sf ../sites-available/$site /etc/nginx/sites-enabled/$site                 ; or die "enabling the site"
	rm -f /etc/nginx/sites-enabled/default

	restart_nginx


	# HTTPS: nginx answers Let's Encrypt's challenge for the host name over HTTP, then the site moves to
	# HTTPS. certbot renews the certificate on its own, and reloads nginx then.
	#
	if test -n "$email"

		if not test -e /etc/letsencrypt/live/$host_name/fullchain.pem

			certbot certonly --non-interactive --agree-tos --email $email --webroot -w /var/www/letsencrypt \
				-d $host_name --deploy-hook "systemctl reload nginx"

			or die "certbot: no certificate for $host_name (see its message above). Let's Encrypt must reach this server under that name, on port 80"
		end

		put $files/nginx/sites-available/site-https $nginx_site
	end
end


rm -rf $files


# ---- Reload -----------------------------------------------------------------------------------------
#
restart_nginx

# A restart, not a reload: the sandbox applies to new processes only.
#
systemctl daemon-reload                                                             ; or die "systemctl daemon-reload"
systemctl restart $php_fpm                                                          ; or die "restarting PHP-FPM"

echo "provision: done"
