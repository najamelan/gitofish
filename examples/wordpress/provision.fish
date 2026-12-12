#!/usr/bin/fish
#
# Sets a Debian server up for the blog, as root: what gitofish needs to exist before it is installed.
# Run by Vagrant (see Vagrantfile); on another server, the same as root, with the files of etc/ in
# /tmp/gitofish-example-etc:
#
#   provision.fish <host name>
#
# Safe to run again: what exists is left alone. Once gitofish is installed, the etc repo manages the
# configuration it writes, so it never overwrites a file.
#
set --global host_name $argv[1]
set --local files     /tmp/gitofish-example-etc

test -n "$host_name"; or begin; echo "usage: provision.fish <host name>" >&2; exit 2; end

function die; echo "provision: $argv" >&2; exit 1; end


# ---- Packages -----------------------------------------------------------------------------------------
#
set --export DEBIAN_FRONTEND noninteractive

apt-get -q update > /dev/null                                                       ; or die "apt-get update"

apt-get -q -y install nginx mariadb-server certbot php-fpm php-mysql php-curl php-gd php-intl \
	php-mbstring php-xml php-zip php-imagick > /dev/null                                ; or die "apt-get install"


# ---- The site's user and group ----------------------------------------------------------------------
#
# PHP runs as web-blog, and gitofish gives the blog's files to its group (the runtime group). nginx joins
# the group, to read the static files.
#
if not id web-blog > /dev/null 2>&1
	useradd --system --user-group --home-dir /nonexistent --shell /usr/sbin/nologin web-blog ; or die "useradd"
end

usermod --append --groups web-blog www-data                                         ; or die "usermod www-data"


# ---- The database, and WordPress's secrets ----------------------------------------------------------
#
# The database password and WordPress's keys live in /etc/wordpress/blog.php, readable by the site's
# group: the blog's wp-config.php includes it, so no secret is in the blog's repo. The etc repo tracks
# it: keep its clones private.
#
set --local secrets /etc/wordpress/blog.php

if not test -e $secrets

	function random --argument-names bytes
		head --bytes $bytes /dev/urandom | base64 --wrap 0 | string replace --all --regex '[+/=]' ''
	end

	set --local lines \
		"<?php" \
		"// The blog's secrets, written by the gitofish WordPress example. Included by wp-config.php." \
		"" \
		"define( 'DB_NAME'    , 'blog'      );" \
		"define( 'DB_USER'    , 'blog'      );" \
		"define( 'DB_PASSWORD', '"( random 24 )"' );" \
		"define( 'DB_HOST'    , 'localhost' );" \
		""

	for key in AUTH_KEY SECURE_AUTH_KEY LOGGED_IN_KEY NONCE_KEY AUTH_SALT SECURE_AUTH_SALT LOGGED_IN_SALT NONCE_SALT
		set --append lines "define( '$key', '"( random 48 )"' );"
	end

	install --directory --mode 0750 --owner root --group web-blog /etc/wordpress   ; or die "mkdir /etc/wordpress"

	# Created with its mode: never readable by others, not even for a moment.
	#
	umask 0027
	printf '%s\n' $lines > $secrets                                                 ; or die "writing $secrets"
	chgrp web-blog $secrets                                                         ; or die "chgrp $secrets"
	chmod 0640 $secrets                                                             ; or die "chmod $secrets"
	umask 0022
end


set --local password ( string match --regex --groups-only "'DB_PASSWORD', '([^']+)'" < $secrets )

test -n "$password"; or die "no DB_PASSWORD in $secrets"

printf '%s\n' \
	"CREATE DATABASE IF NOT EXISTS blog;" \
	"CREATE USER IF NOT EXISTS 'blog'@'localhost' IDENTIFIED BY '$password';" \
	"ALTER USER 'blog'@'localhost' IDENTIFIED BY '$password';" \
	"GRANT ALL PRIVILEGES ON blog.* TO 'blog'@'localhost';" \
	| mariadb                                                                       ; or die "creating the database"


# ---- The site's nginx and PHP configuration ---------------------------------------------------------
#
# Written once. Then it is the etc repo's: change it there, push, and gitofish checks and reloads.
#
function put --argument-names source target
	test -e $target; and return 0

	# Through a new file: a failure leaves no half-written one, that the next run would keep.
	#
	# (`string replace` fails when there is nothing to replace: check what it wrote instead.)
	#
	string replace --all '@HOST_NAME@' $host_name < $source > $target.new
	test -s $target.new                                                             ; or die "writing $target"
	chmod 0644 $target.new                                                          ; or die "chmod $target"
	mv $target.new $target                                                          ; or die "writing $target"
	echo "provision: wrote $target"
end


set --local php ( path dirname /etc/php/*/fpm/pool.d )[1]

test -d "$php"; or die "PHP-FPM has no /etc/php/<version>/fpm/pool.d"

put $files/nginx/sites-available/blog /etc/nginx/sites-available/blog
put $files/php/fpm/pool.d/blog.conf   $php/pool.d/blog.conf


# The blog in place of nginx's default site, which would answer any name first. Only on the first run:
# afterwards, sites-enabled is the etc repo's too.
#
if not test -e /etc/nginx/sites-enabled/blog -o -e /etc/gitofish
	ln -s ../sites-available/blog /etc/nginx/sites-enabled/blog                    ; or die "enabling the site"
	rm -f /etc/nginx/sites-enabled/default
end


# Let's Encrypt's challenges: see the nginx site.
#
install --directory --mode 0755 /var/www/letsencrypt                               ; or die "mkdir /var/www/letsencrypt"

rm -rf $files


# ---- Reload -----------------------------------------------------------------------------------------
#
# A restart, so that nginx's workers get their new group.
#
nginx -t 2> /dev/null; or begin; nginx -t; die "nginx -t"; end

systemctl restart nginx                                                            ; or die "restarting nginx"
systemctl reload  php( path basename ( path dirname $php ) )-fpm                     ; or die "reloading PHP-FPM"

echo "provision: done"
