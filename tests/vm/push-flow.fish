#!/usr/bin/fish
#
# End-to-end test of the push flow (spec §2.3), on the test VM in the `installed` state, from the host
# as the developer `admin`, through real SSH and gitolite.
#
#   ci/vm.fish test-push      (builds the static binary, restores `installed`, runs this)
#
#   ci/vm.fish test-e2e       (a fresh installation with the real binary, then runs this)
#
#   tests/vm/push-flow.fish [<binary>]
#
# With <binary>: installs it over the placeholder first. The `installed` snapshot has no real binary,
# so that it doesn't have to be rebuilt for every change of the Rust code. Without: the installer
# installed the real binary (test-e2e).
#
# Output: one PASS/FAIL line per check. Exit status: the number of failures.

set --global repo     ( realpath ( status dirname )/../.. )
set --global ssh      ssh -F $repo/vm/.state/ssh_config
set --global work     ( mktemp --directory )
set --global failures 0
set --global binary   $argv[1]

test -z "$binary"; or test -f "$binary"; or begin; echo "usage: push-flow.fish [<static gitofish binary>]"; exit 2; end

function root; $ssh default sudo $argv; end
function as_content; $ssh default "cd / && sudo -u content $argv"; end
function as_www; $ssh default "cd / && sudo -u www-data $argv"; end
function head_of; $ssh default "cd / && sudo -u gitcontent git --git-dir=/home/gitcontent/repositories/$argv[1].git symbolic-ref HEAD"; end

function dev
	env GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 GIT_TEMPLATE_DIR=$work/tpl \
		GIT_AUTHOR_NAME=admin GIT_AUTHOR_EMAIL=a@x GIT_COMMITTER_NAME=admin GIT_COMMITTER_EMAIL=a@x \
		GIT_SSH_COMMAND="$ssh" git -c protocol.file.allow=always $argv
end

function ok  --argument-names what; if $argv[2..]; echo "PASS  $what"; else; echo "FAIL  $what"; set failures (math $failures + 1); end; end
function nok --argument-names what; if not $argv[2..]; echo "PASS  $what"; else; echo "FAIL  $what (succeeded)"; set failures (math $failures + 1); end; end
function eq  --argument-names what actual expected
	if test "$actual" = "$expected"; echo "PASS  $what"; else; echo "FAIL  $what: expected '$expected', got '$actual'"; set failures (math $failures + 1); end
end
function has --argument-names what text pattern
	if string match --quiet -- "*$pattern*" "$text"; echo "PASS  $what"; else; echo "FAIL  $what: no '$pattern' in:"; printf '      %s\n' $text; set failures (math $failures + 1); end
end

mkdir $work/tpl
set --local T /srv/gitofish/website
set --local G /var/lib/gitofish/website.git

if test -n "$binary"
	echo "== install the real binary"
	$ssh default 'cat > /tmp/gitofish' < $binary
	root install -o root -g gitofish -m 0750 /tmp/gitofish /usr/local/lib/gitofish/gitofish
end

echo "== H8 fetch before any tree"
ok  "ls-remote website (no tree yet)" dev ls-remote git:website

echo "== H1 first push"
dev init -q -b deploy $work/web
dev -C $work/web remote add origin git:website
echo v1 > $work/web/index.html; mkdir $work/web/lib; echo a > $work/web/lib/a.php
dev -C $work/web add . ; dev -C $work/web commit -qm web1
ok  "first push" dev -C $work/web push -q origin deploy
eq  "tree index.html" ( root cat $T/index.html ) v1
eq  "tree modes"      ( root stat -c "'%a %U:%G'" $T $T/index.html $T/lib | string join ' / ' ) "2750 content:www-data / 640 content:www-data / 2750 content:www-data"
eq  "bare = dev"      ( dev ls-remote git:website refs/heads/deploy | string split \t )[1] ( dev -C $work/web rev-parse deploy )

echo "== H4 fast-forward"
echo v2 > $work/web/index.html; dev -C $work/web commit -qam web2
ok  "push" dev -C $work/web push -q origin deploy
eq  "tree v2" ( root cat $T/index.html ) v2

echo "== H5 server change: the next push is rejected by PRE_GIT's sync"
as_content "sh -c 'echo hacked > $T/evil.php'"
echo v3 > $work/web/index.html; dev -C $work/web commit -qam web3
nok "push rejected" dev -C $work/web push -q origin deploy
ok  "H3 fetch" dev -C $work/web fetch -q origin
eq  "dev sees the server commit" ( dev -C $work/web log -1 --format=%s origin/deploy ) "SECURITY: New/Modified files appeared on server"
ok  "merge" dev -C $work/web merge -q --no-edit origin/deploy
ok  "push after merge" dev -C $work/web push -q origin deploy
eq  "tree v3" ( root cat $T/index.html ) v3
eq  "evil.php kept" ( root cat $T/evil.php ) hacked

echo "== ignored files: reported to the developer, never committed"
echo "cache/" > $work/web/.gitignore; dev -C $work/web add .gitignore; dev -C $work/web commit -qm ignore
ok  "push .gitignore" dev -C $work/web push -q origin deploy
as_content mkdir $T/cache
as_content "sh -c 'echo evil > $T/cache/shell.php'"
set --local out ( dev -C $work/web fetch origin 2>&1 | string collect )
ok  "the fetch tells the developer" string match --quiet -- "*ignored files appeared in the tree*cache/shell.php*" $out
eq  "nothing committed" ( dev -C $work/web rev-parse origin/deploy ) ( dev -C $work/web rev-parse deploy )
set out ( dev -C $work/web fetch origin 2>&1 | string collect )
nok "once" string match --quiet -- '*ignored files appeared*' $out
as_content rm -r $T/cache

echo "== modes, groups and owners changed on the server"
ok  "up to date" dev -C $work/web pull -q --no-rebase --no-edit origin deploy
as_content chmod 0644 $T/index.html
ok  "fetch" dev -C $work/web fetch -q origin
has "the mode is recorded" ( dev -C $work/web show origin/deploy:.gitofish.yml | string collect ) '"index.html": 0644'
ok  "merge" dev -C $work/web merge -q --no-edit origin/deploy
root chgrp content $T/lib/a.php
set out ( dev -C $work/web fetch origin 2>&1 | string collect )
has "a changed group fails the fetch" "$out" "it must be the runtime group 'www-data'"
has "naming the path"                 "$out" "$T/lib/a.php (content)"
root chgrp www-data $T/lib/a.php
ok  "fetch after chgrp" dev -C $work/web fetch -q origin
root chown root $T/lib/a.php
set out ( dev -C $work/web fetch origin 2>&1 | string collect )
has "a foreign owner is reported"     "$out" "tracked files the file owner doesn't own:"
has "with the owner"                  "$out" "lib/a.php (root)"
set out ( dev -C $work/web fetch origin 2>&1 | string collect )
nok "once" string match --quiet -- "*doesn't own*" $out
root chown content $T/lib/a.php
ok  "push the recorded mode" dev -C $work/web push -q origin deploy
eq  "kept by the deploy" ( root stat -c %a $T/index.html ) 644

echo "== failing deploy is rejected and the tree restored"
# An empty folder the file owner can't write to: git doesn't see it, the checkout fails in it.
as_content mkdir -m 0550 $T/locked
set --local before ( dev -C $work/web rev-parse deploy )
mkdir $work/web/locked; echo v4 > $work/web/index.html; echo n > $work/web/locked/new
dev -C $work/web add . ; dev -C $work/web commit -qm web4
nok "push rejected" dev -C $work/web push origin deploy
as_content chmod 0750 $T/locked
eq  "bare unchanged" ( dev ls-remote git:website refs/heads/deploy | string split \t )[1] $before
eq  "tree back to v3" ( root cat $T/index.html ) v3
nok "no locked/new" root test -e $T/locked/new

echo "== H9 the lock"
set --local L /var/lib/gitofish/website.lock
eq  "released after every operation" ( root cat $L | string collect ) ""

# A live process of the file owner holds the lock for 4 seconds: the lock file records its pid and start
# time, as for a gitolite transaction. Its stdio must not keep the ssh session open.
#
as_content "sh -c 'sleep 4 </dev/null >/dev/null 2>&1 & echo \$! \$(cut -d\" \" -f22 /proc/\$!/stat) > $L'"
set --local t0 ( date +%s )
set --local out ( dev -C $work/web fetch origin 2>&1 )
set --local waited ( math ( date +%s ) - $t0 )
ok  "the fetch waited for the holder (>= 3s: $waited s)" test $waited -ge 3
ok  "and said so" string match --quiet '*waiting for another operation*' -- $out

dev -C $work/web reset -q --hard origin/deploy
dev clone -q git:website $work/web2
for i in 1 2
	set --local d $work/web; test $i = 2; and set d $work/web2
	echo "dev$i" > $d/race.txt; dev -C $d add race.txt; dev -C $d commit -qm "race $i"
end
dev -C $work/web  push -q origin deploy > $work/p1 2>&1 &
dev -C $work/web2 push -q origin deploy > $work/p2 2>&1 &
wait
set --local landed ( dev ls-remote git:website refs/heads/deploy | string split \t )[1]
set --local wins 0
contains -- $landed ( dev -C $work/web rev-parse deploy ) ( dev -C $work/web2 rev-parse deploy ); and set wins 1
eq  "one of the two concurrent pushes landed" $wins 1
eq  "the other was rejected" ( grep --files-with-matches rejected $work/p1 $work/p2 | count ) 1
eq  "tree = bare" ( as_content git --git-dir=$G rev-parse deploy ) $landed
eq  "tree has the winner's file" ( root cat $T/race.txt | string match --regex '^dev[12]$' | count ) 1
eq  "lock released" ( root cat $L | string collect ) ""

echo "== H6 submodules"
dev -C $work/web pull -q --no-rebase --no-edit origin deploy
dev init -q -b deploy $work/css
echo 'body{}' > $work/css/style.css; dev -C $work/css add . ; dev -C $work/css commit -qm css1
ok  "push css (not deployed itself)" dev -C $work/css push -q git:css deploy
ok  "add the submodule" dev -C $work/web submodule add -q -b deploy ../css css
dev -C $work/web commit -qm "add css"
ok  "push website with the submodule" dev -C $work/web push -q origin deploy
eq  "tree has css/style.css" ( root cat $T/css/style.css ) 'body{}'
eq  "the submodule is on deploy" ( as_content git --git-dir=$G/modules/css symbolic-ref HEAD ) refs/heads/deploy
eq  "its remote is gitolite" ( as_content git --git-dir=$G/modules/css remote get-url gitolite ) gitofish://gitolite/css

echo 'body{color:red}' > $work/web/css/style.css; dev -C $work/web/css commit -qam css2
ok  "push css2" dev -C $work/web/css push -q origin deploy
dev -C $work/web commit -qam "bump css"
ok  "push the bumped pointer" dev -C $work/web push -q origin deploy
eq  "tree has css2" ( root cat $T/css/style.css ) 'body{color:red}'

as_content "sh -c 'echo hacked > $T/css/style.css'"
echo v5 > $work/web/index.html; dev -C $work/web commit -qam web5
nok "a server change in the submodule rejects the next push" dev -C $work/web push -q origin deploy
dev -C $work/web fetch -q origin
dev -C $work/web/css fetch -q origin
eq  "the submodule repo has the server commit" ( dev -C $work/web/css log -1 --format=%s origin/deploy ) "SECURITY: New/Modified files appeared on server"
eq  "the superproject records it" ( dev -C $work/web ls-tree origin/deploy css | string split --fields 3 ' ' | string split \t )[1] ( dev -C $work/web/css rev-parse origin/deploy )

echo "== FIX-PERMISSIONS: the modes of .gitofish.yml, set by the file owner"
ok  "merge the server commits" dev -C $work/web merge -q --no-edit origin/deploy
mkdir -p $work/web/uploads; touch $work/web/uploads/.keep
printf '%s\n' 'uploads/*' '!uploads/.keep' > $work/web/.gitignore
printf '%s\n' 'permissions:' '  uploads: 2770' '  index.html: 0600' > $work/web/.gitofish.yml
echo v6 > $work/web/index.html; dev -C $work/web add index.html .gitofish.yml .gitignore uploads; dev -C $work/web commit -qm web6
ok  "push" dev -C $work/web push -q origin deploy
eq  "tree v6" ( root cat $T/index.html ) v6
eq  "index.html 0600" ( root stat --format=%a $T/index.html ) 600
eq  "uploads 2770, the runtime group may write" ( root stat --format="'%a %U:%G'" $T/uploads ) "2770 content:www-data"
eq  "other files keep the defaults" ( root stat --format=%a $T/css/style.css ) 640
as_www "sh -c 'echo upload > $T/uploads/photo.jpg'"
eq  "the runtime user can upload" ( root cat $T/uploads/photo.jpg ) upload
printf '%s\n' 'permissions:' '  uploads: 2770' '  index.html: 0600' '  missing.php: 0600' > $work/web/.gitofish.yml
echo v7 > $work/web/index.html; dev -C $work/web commit -qam web7
nok "a rule for a missing path rejects the push" dev -C $work/web push -q origin deploy
eq  "tree back to v6" ( root cat $T/index.html ) v6
eq  "with v6's modes" ( root stat --format=%a $T/index.html ) 600
eq  "the upload survived" ( root cat $T/uploads/photo.jpg ) upload
dev -C $work/web reset -q --hard HEAD~1

echo "== a new repo with a new runtime group: content joins it when gitolite.conf changes (§5.4)"
root groupadd web-blog
dev clone -q git:gitolite-admin $work/admin
# A repo in gitolite.conf: deployed to /srv/gitofish/<name> when it has a group, extra lines after it.
#
function add_repo --argument-names name group
	printf '%s\n' '' "repo $name" '    RW+CDM = admin content' '    config  uploadpack.allowAnySHA1InWant = true' >> $work/admin/conf/gitolite.conf
	test -n "$group"; or return 0
	printf '%s\n' "    option  ENV.GTF_TREE = /srv/gitofish/$name" "    option  ENV.GTF_RUNTIME_GROUP = $group" $argv[3..] >> $work/admin/conf/gitolite.conf
end
add_repo blog web-blog
dev -C $work/admin commit -qam "add blog"
ok  "push gitolite-admin" dev -C $work/admin push -q origin HEAD
ok  "content is in web-blog before the first push" string match --quiet '*web-blog*' -- ( root id --groups --name content )
eq  "blog starts on deploy, the default branch (Q66)" ( head_of blog ) refs/heads/deploy
dev init -q -b deploy $work/blog
echo hi > $work/blog/index.html; dev -C $work/blog add .; dev -C $work/blog commit -qm blog1
ok  "first push to blog" dev -C $work/blog push -q git:blog deploy
eq  "the tree belongs to web-blog" ( root stat --format="'%a %U:%G'" /srv/gitofish/blog /srv/gitofish/blog/index.html | string join ' / ' ) "2750 content:web-blog / 640 content:web-blog"

echo "== GTF_REMOVE_DOT_GIT with a submodule: no .git anywhere in the tree, and everything still works"
add_repo widgets ""
add_repo hidden web-blog "    option  ENV.GTF_REMOVE_DOT_GIT = true"
add_repo live web-blog "    option  ENV.GTF_BRANCH = live"
dev -C $work/admin commit -qam "add hidden, widgets and live"
ok  "push gitolite-admin" dev -C $work/admin push -q origin HEAD
eq  "a repo with GTF_BRANCH starts on it (Q66)" ( head_of live ) refs/heads/live
dev init -q -b deploy $work/widgets
echo 'w1' > $work/widgets/w.js; dev -C $work/widgets add .; dev -C $work/widgets commit -qm w1
ok  "push widgets" dev -C $work/widgets push -q git:widgets deploy
dev init -q -b deploy $work/hidden
dev -C $work/hidden remote add origin git:hidden
ok  "add the submodule" dev -C $work/hidden submodule add -q -b deploy ../widgets widgets
echo hi > $work/hidden/index.html; dev -C $work/hidden add .; dev -C $work/hidden commit -qm h1
ok  "first push" dev -C $work/hidden push -q origin deploy
set --local H /srv/gitofish/hidden
eq  "the submodule is deployed" ( root cat $H/widgets/w.js ) w1
nok "no .git in the tree" root test -e $H/.git
nok "no .git in the submodule" root test -e $H/widgets/.git
as_content "sh -c 'echo hacked > $H/widgets/w.js'"
echo h2 > $work/hidden/index.html; dev -C $work/hidden commit -qam h2
nok "a server change in the submodule rejects the push" dev -C $work/hidden push -q origin deploy
dev -C $work/hidden fetch -q origin
dev -C $work/hidden/widgets fetch -q origin
eq  "widgets has the server commit" ( dev -C $work/hidden/widgets log -1 --format=%s origin/deploy ) "SECURITY: New/Modified files appeared on server"
eq  "hidden records it" ( dev -C $work/hidden ls-tree origin/deploy widgets | string split --fields 3 ' ' | string split \t )[1] ( dev -C $work/hidden/widgets rev-parse origin/deploy )
ok  "merge" dev -C $work/hidden merge -q --no-edit origin/deploy
ok  "push after merge" dev -C $work/hidden push -q origin deploy
eq  "tree h2" ( root cat $H/index.html ) h2
eq  "the server change kept" ( root cat $H/widgets/w.js ) hacked
nok "still no .git in the submodule" root test -e $H/widgets/.git

echo "== a repo is checked out in one place only (Q65)"
dev -C $work/blog remote add origin git:blog
ok  "add css, website's submodule, to blog too" dev -C $work/blog submodule add -q -b deploy ../css css
dev -C $work/blog commit -qm "css as well"
set --local out ( dev -C $work/blog push origin deploy 2>&1 )
ok  "the push is rejected" test $status -ne 0
ok  "saying where css is checked out" string match --quiet '*css*checked out at*website/css*' -- $out
nok "blog has no css" root test -e /srv/gitofish/blog/css/style.css

echo "== a runtime group that is never allowed"
add_repo evil sudo
dev -C $work/admin commit -qam "add evil"
set --local out ( dev -C $work/admin push origin HEAD 2>&1 )
ok  "the admin push still lands" test $status -eq 0
ok  "and says the group is refused" string match --quiet '*could not join*sudo*evil*' -- $out
nok "without git's default branch hint" string match --quiet '*initial branch*' -- $out
nok "content is not in sudo" string match --quiet '* sudo *' -- " "( root id --groups --name content )" "
ok  "the SSH keys still work after the refusal" dev ls-remote git:blog

echo "== the journal has gitofish's log"
ok  "journal entries" test ( root journalctl -t gitofish --no-pager -o cat | count ) -gt 0

rm -rf $work
echo
if test $failures -eq 0
	set_color --bold green; echo "All push flow checks passed."; set_color normal
else
	set_color --bold red; echo "$failures push flow check(s) failed."; set_color normal
end

exit $failures
