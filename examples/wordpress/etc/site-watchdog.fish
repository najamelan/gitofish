#!/usr/bin/fish
#
# The site's watchdog, /usr/local/sbin/site-watchdog: run every 5 minutes by site-watchdog.timer. It asks
# nginx, on this server, for the site's home page through PHP and the database, past the page cache. A
# check fails when the answer isn't 2xx or 3xx within 20 seconds: "Error establishing a database
# connection" is a 500, a PHP that doesn't answer a 502 or 504.
#
# 1. After 3 failed checks in a row (10 minutes), it restarts MariaDB, PHP-FPM and nginx.
# 2. After 6 (25 minutes), it reboots the server: but not in the 30 minutes after a boot, and at most
#    once a day. A site the reboot didn't bring back has another problem: it waits for you then.
#
# What it does goes to the journal: journalctl -u site-watchdog. Written by the gitofish WordPress
# example's provision.fish; its settings are in /etc/systemd/system/site-watchdog.service.
#
# This doesn't replace a check from outside, which also sees the network, DNS and the certificate, and
# tells you: DigitalOcean's uptime checks, say.
#
set --local url          $SITE_WATCHDOG_URL
set --local restart_at   ( string replace --regex '^$' 3     -- "$SITE_WATCHDOG_RESTART_AFTER" )
set --local reboot_at    ( string replace --regex '^$' 6     -- "$SITE_WATCHDOG_REBOOT_AFTER"  )
set --local min_uptime   ( string replace --regex '^$' 1800  -- "$SITE_WATCHDOG_MIN_UPTIME"    )
set --local reboot_every ( string replace --regex '^$' 86400 -- "$SITE_WATCHDOG_REBOOT_EVERY"  )

# The failed checks since the last good one: in /run, so a boot starts counting again. The last reboot
# the watchdog made: in /var/lib, so it outlives the boot.
#
set --local failures_file /run/site-watchdog/failures
set --local rebooted_file /var/lib/site-watchdog/rebooted

test -n "$url"; or begin; echo "SITE_WATCHDOG_URL isn't set: see site-watchdog.service" >&2; exit 2; end

mkdir -p /run/site-watchdog /var/lib/site-watchdog


# The check: on this server, whatever DNS says. A site on HTTPS is asked over HTTPS: its certificate is
# for its name.
#
set --local host ( string replace --regex '^https?://([^/:]+).*$' '$1' -- $url )
set --local port 80
string match --quiet 'https://*' -- $url; and set port 443

set --local code ( curl --silent --output /dev/null --max-time 20 --resolve $host:$port:127.0.0.1 \
	--write-out '%{http_code}' -- $url )

set --local failures ( cat $failures_file 2> /dev/null; or echo 0 )

if string match --quiet --regex '^[23][0-9][0-9]$' -- $code

	test $failures -gt 0; and echo "the site answers again ($code), after $failures failed checks"
	rm -f $failures_file
	exit 0
end

set failures ( math $failures + 1 )
echo $failures > $failures_file

echo "check $failures failed: $url answered $code"


if test $failures -eq $restart_at

	echo "restarting MariaDB, PHP-FPM and nginx"
	systemctl restart mariadb 'php*-fpm.service' nginx
	exit 1
end

test $failures -ge $reboot_at; or exit 1


set --local uptime   ( string split --fields 1 . < /proc/uptime )
set --local now      ( date +%s )
set --local rebooted ( cat $rebooted_file 2> /dev/null; or echo 0 )

if test $uptime -lt $min_uptime
	echo "not rebooting: the server is up since $uptime seconds only"

else if test ( math $now - $rebooted ) -lt $reboot_every
	echo "not rebooting: the watchdog rebooted at "( date --date @$rebooted '+%F %T' )", and the site didn't come back"

else
	echo "rebooting the server"
	echo $now > $rebooted_file
	systemctl reboot
end

exit 1
