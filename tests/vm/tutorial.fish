#!/usr/bin/fish --no-config
#
# Runs the book's tutorial (book/src/tutorial.md) on a fresh `provisioned` VM, as written: the code
# blocks are read from the markdown and executed, so the book and this test can't drift apart.
#
#   ci/vm.fish test-tutorial      (builds the static binary, restores `provisioned`, runs this)
#
#   tests/vm/tutorial.fish <static gitofish binary>
#
# The VM plays `server.example.org`: an ssh wrapper first in PATH points that name at it, so the
# tutorial's commands run unchanged. HOME is a scratch directory with the developer's key
# (~/.ssh/id_ed25519) and git identity; git's system config and templates (hooks) of this machine
# are left out. What the tutorial assumes and this script provides:
#
# - a user `admin` on the server that can log in with that key, but has no sudo yet (step 1 grants
#   it, as the tutorial shows);
# - `cargo build` (step 2) is replaced by copying <binary> where the configuration expects it.
#
# Output: one PASS/FAIL line per check. Exit status: the number of failures.

set --global repo     ( realpath ( status dirname )/../.. )
set --global book     $repo/book/src/tutorial.md
set --global vagrant  ssh -F $repo/vm/.state/ssh_config default
set --global work     ( mktemp --directory --tmpdir gitofish-tutorial.XXXXXX )
set --global failures 0
set --global binary   $argv[1]

test -f "$binary"; or begin; echo "usage: tutorial.fish <static gitofish binary>"; exit 2; end


# The n-th fenced code block of the tutorial.
#
function block --argument-names n
	awk -v n=$n '/^```/ { if (inb) { inb=0; c++ } else { inb=1 }; next } inb && c == n-1 { print }' $book
end

# Run code (the remaining arguments, one line each) locally, as the developer: in <dir>, with the scratch HOME and the ssh wrapper.
#
function here --argument-names dir
	set --local code ( string join \n -- $argv[2..] | string collect )
	pushd $dir
		env HOME=$work PATH=( string join : $work/bin $PATH ) GIT_CONFIG_NOSYSTEM=1 GIT_TEMPLATE_DIR=$work/tpl sh -ec $code
		set --local status_ $status
	popd
	return $status_
end

function root;  $vagrant sudo $argv; end
function page;  $vagrant curl --silent http://localhost/; end
function code_; $vagrant curl --silent --output /dev/null --write-out '%{http_code}' http://localhost/; end

function ok  --argument-names what; if $argv[2..]; echo "PASS  $what"; else; echo "FAIL  $what"; set failures (math $failures + 1); end; end
function nok --argument-names what; if not $argv[2..]; echo "PASS  $what"; else; echo "FAIL  $what (succeeded)"; set failures (math $failures + 1); end; end
function has --argument-names what text pattern
	if string match --quiet -- "*$pattern*" "$text"; echo "PASS  $what"; else; echo "FAIL  $what: no '$pattern' in:"; printf '      %s\n' $text; set failures (math $failures + 1); end
end
function hasnt --argument-names what text pattern
	if not string match --quiet -- "*$pattern*" "$text"; echo "PASS  $what"; else; echo "FAIL  $what: '$pattern' in:"; printf '      %s\n' $text; set failures (math $failures + 1); end
end


# The blocks are found by position: when the tutorial gains or loses one, fail here, clearly, rather
# than run the wrong code.
#
set --local first_lines \
	1  'ssh admin@server.example.org sudo -n true' \
	2  '# on the server, as root'                  \
	3  'ssh admin@server.example.org sudo apt-get' \
	5  'server:'                                   \
	6  'gitofish/installer/gitofish-install.fish'  \
	7  'ssh gitcontent@server.example.org info'    \
	9  '# /etc/nginx/sites-available/website'      \
	10 'sudo ln -s'                                \
	11 'mkdir website'                             \
	12 'git remote add live'                       \
	13 'ssh admin@server.example.org "sudo -u content' \
	14 "echo '<p>second version</p>'"              \
	15 'git fetch live'                            \
	16 'git merge live/deploy'

for i in ( seq 1 2 ( count $first_lines ) )
	set --local n     $first_lines[$i]
	set --local start $first_lines[(math $i + 1)]
	string match --quiet -- "$start*" ( block $n )[1]
	or begin; echo "tutorial.md changed: block $n doesn't start with '$start': update tests/vm/tutorial.fish"; exit 100; end
end


echo "== setup: the developer's machine, and a server reachable as admin"

mkdir -p $work/bin $work/.ssh $work/tpl
ssh-keygen -q -t ed25519 -N "" -C alice@tutorial -f $work/.ssh/id_ed25519
printf '[user]\n\tname = alice\n\temail = alice@example.org\n' > $work/.gitconfig

set --local host_ip ( string match --regex --groups-only '^\s*HostName\s+(\S+)' < $repo/vm/.state/ssh_config )[1]
set --local port    ( string match --regex --groups-only '^\s*Port\s+(\S+)'     < $repo/vm/.state/ssh_config )[1]

printf '%s\n' "Host server.example.org" "  HostName $host_ip" "  Port $port" \
	"  IdentityFile $work/.ssh/id_ed25519" "  IdentitiesOnly yes" "  StrictHostKeyChecking no" \
	"  UserKnownHostsFile /dev/null" "  LogLevel ERROR" > $work/ssh_config

printf '%s\n' "#!/usr/bin/fish --no-config" "exec /usr/bin/ssh -F $work/ssh_config \$argv" > $work/bin/ssh
chmod +x $work/bin/ssh

printf '%s\n' \
	"useradd --create-home --shell /bin/bash admin" \
	"install -d -o admin -g admin -m 0700 /home/admin/.ssh" \
	"echo '"( cat $work/.ssh/id_ed25519.pub )"' > /home/admin/.ssh/authorized_keys" \
	"chown admin:admin /home/admin/.ssh/authorized_keys" \
	"command -v curl > /dev/null || apt-get install --quiet --assume-yes curl > /dev/null" \
	| $vagrant sudo sh -e

# The gitofish repository, as the tutorial expects it next to server.yml, with a built binary.
#
mkdir -p $work/gitofish/target/x86_64-unknown-linux-musl/release
cp $binary $work/gitofish/target/x86_64-unknown-linux-musl/release/gitofish
ln -s $repo/installer $work/gitofish/installer


echo "== step 1: prepare the server"

set --local out ( here $work ( block 1 ) 2>&1 )
hasnt "no sudo before step 1" "$out" ok

block 2 | $vagrant sudo sh -e
set out ( here $work ( block 1 ) 2>&1 )
has   "sudo without a password after step 1" "$out" ok

ok    "nginx installed" here $work ( block 3 )
ok    "www-data exists" root getent group www-data


echo "== step 3: the configuration"

block 5 > $work/server.yml


echo "== step 4: install"

ok    "installer" here $work ( block 6 )


echo "== step 5: check access"

set out ( here $work ( block 7 ) 2>&1 )
has   "hello alice"        "$out" "hello alice, this is gitcontent@"
has   "gitolite-admin"     "$out" ( printf ' R W\tgitolite-admin' )
has   "website"            "$out" ( printf ' R W\twebsite' )


echo "== step 6: the web server"

block 9 | root tee /etc/nginx/sites-available/website > /dev/null
block 10 | here $work "ssh admin@server.example.org sh -e"
ok    "nginx config valid" root nginx -t
set --local c ( code_ )
test "$c" = 404; and echo "PASS  404 before the first deploy"; or begin; echo "FAIL  before the first deploy: expected 404, got $c"; set failures (math $failures + 1); end


echo "== steps 7 and 8: create the site, deploy"

ok    "create the site" here $work ( block 11 )
ok    "first push"      here $work/website ( block 12 )
has   "the page is live" ( page | string collect --allow-empty ) "<h1>Hello from gitofish</h1>"


echo "== step 9: a server change"

ok    "change a file on the server" here $work ( block 13 )

set out ( here $work/website ( block 14 ) 2>&1 )
set --local push_status $status
test $push_status -ne 0; and echo "PASS  push rejected"; or begin; echo "FAIL  push accepted"; set failures (math $failures + 1); end
has   "fetch first" "$out" "(fetch first)"

set out ( here $work/website ( block 15 ) 2>&1 )
has   "the server commit" "$out" "SECURITY: New/Modified files appeared on server"
has   "shows the change"  "$out" "+hacked"

set --local merge ( block 16 )
set out ( here $work/website $merge[1] 2>&1 )
has   "merge conflict as announced" "$out" "CONFLICT (content): Merge conflict in index.html"
ok    "resolve and push" here $work/website ( string join \n -- $merge[2..] )

set --local final ( page | string collect --allow-empty )
has   "the page has the second version" "$final" "<p>second version</p>"
hasnt "and not the server's change"     "$final" "hacked"


rm -rf $work
echo
if test $failures -eq 0
	set_color --bold green; echo "The tutorial works as written."; set_color normal
else
	set_color --bold red; echo "$failures tutorial check(s) failed."; set_color normal
end
exit $failures
