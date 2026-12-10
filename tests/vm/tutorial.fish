#!/usr/bin/fish --no-config
#
# Runs the book's tutorial (book/src/tutorial.md) on a fresh `provisioned` VM, as written, then the
# examples of the gitolite-admin chapter (admins/adding-a-repo.md: a developer, a site, a submodule
# repo, used as the submodules chapter says), and those of the etc chapter (admins/etc.md: its `etc`
# section in the tutorial's server.yml, the clone, a first change): the code blocks are read from the
# markdown and executed, so the book and this test can't drift apart.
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


# The n-th fenced code block of a chapter (default: the tutorial). A fence may be indented, inside a
# list item: its indentation is removed from the block's lines.
#
function block_of --argument-names file n
	awk -v n=$n '
		/^ *```/ { if (inb) { inb=0; c++ } else { inb=1; ind=match($0, /[^ ]/) - 1 }; next }
		inb && c == n-1 { print substr($0, ind + 1) }
	' $file
end

function block --argument-names n
	block_of $book $n
end

# Check that block n of a chapter starts with the given text: the blocks are found by position, so
# when a chapter gains or loses one, fail clearly rather than run the wrong code.
#
function expect_block --argument-names file n start
	string match --quiet -- "$start*" ( block_of $file $n )[1]
	or begin; echo "$file changed: block $n doesn't start with '$start': update tests/vm/tutorial.fish"; exit 100; end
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
function eq  --argument-names what actual expected
	if test "$actual" = "$expected"; echo "PASS  $what"; else; echo "FAIL  $what: expected '$expected', got '$actual'"; set failures (math $failures + 1); end
end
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
	expect_block $book $first_lines[$i] $first_lines[(math $i + 1)]
end

set --global admin_book $repo/book/src/admins/adding-a-repo.md
set --global subs_book  $repo/book/src/developers/submodules.md

expect_block $admin_book 1 'git clone gitcontent@server.example.org:gitolite-admin'
expect_block $admin_book 2 'gitolite-admin/'
expect_block $admin_book 3 '# Initial configuration written by the gitofish installer.'
expect_block $admin_book 4 'cp ~/bob.pub keydir/bob.pub'
expect_block $admin_book 5 '@gitofish-admins = alice'
expect_block $admin_book 6 'git add keydir/bob.pub conf/gitolite.conf'
expect_block $admin_book 7 'repo blog'
expect_block $admin_book 8 'repo css'
expect_block $subs_book  1 'git submodule add -b deploy ../css css'
expect_block $subs_book  2 'cd css'

set --global etc_book $repo/book/src/admins/etc.md

expect_block $etc_book 1 'etc:'
expect_block $etc_book 4 'umask 077'
expect_block $etc_book 5 'cd server-etc'

# The one command the chapter gives inline, in the text of a list item.
#
set --global groupadd ( string match --regex --groups-only '`(sudo groupadd --system web-blog)`' < $admin_book )
test -n "$groupadd"; or begin; echo "$admin_book changed: no `sudo groupadd --system web-blog`"; exit 100; end


echo "== setup: the developer's machine, and a server reachable as admin"

mkdir -p $work/bin $work/.ssh $work/tpl
ssh-keygen -q -t ed25519 -N "" -C alice@tutorial -f $work/.ssh/id_ed25519
printf '[user]\n\tname = alice\n\temail = alice@example.org\n' > $work/.gitconfig

set --local host_ip ( string match --regex --groups-only '^\s*HostName\s+(\S+)' < $repo/vm/.state/ssh_config )[1]
set --local port    ( string match --regex --groups-only '^\s*Port\s+(\S+)'     < $repo/vm/.state/ssh_config )[1]

printf '%s\n' "Host server.example.org" "  HostName $host_ip" "  Port $port" \
	"  IdentityFile $work/.ssh/id_ed25519" "  IdentitiesOnly yes" "  BatchMode yes" "  StrictHostKeyChecking no" \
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

# With the etc chapter's section: it must be there at the first install.
#
begin; block 5; echo; block_of $etc_book 1; end > $work/server.yml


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



# ---- Repos and developers: gitolite-admin (book/src/admins/adding-a-repo.md) ---------------------

echo "== gitolite-admin: clone it"

set --local ga $work/gitolite-admin

ok    "clone gitolite-admin" here $work ( block_of $admin_book 1 )

set --local files ( find $ga -path $ga/.git -prune -o -type f -printf '%P\n' | sort )
eq    "its files, as the chapter shows them" "$files" "conf/gitolite.conf keydir/alice.pub"

set --local shown ( block_of $admin_book 3 | string collect )
set --local real  ( cat $ga/conf/gitolite.conf | string collect )
eq    "gitolite.conf is the chapter's, line for line" "$real" "$shown"


echo "== gitolite-admin: adding a developer"

# bob has a key of his own, and his own way in: the same host, with his key only.
#
ssh-keygen -q -t ed25519 -N "" -C bob@tutorial -f $work/.ssh/bob
cp $work/.ssh/bob.pub $work/bob.pub
string replace "id_ed25519" "bob" < $work/ssh_config > $work/ssh_config_bob

function as_bob --argument-names dir
	set --local code ( string join \n -- $argv[2..] | string collect )
	pushd $dir
		env HOME=$work GIT_CONFIG_NOSYSTEM=1 GIT_TEMPLATE_DIR=$work/tpl GIT_SSH_COMMAND="/usr/bin/ssh -F $work/ssh_config_bob" \
			GIT_AUTHOR_NAME=bob GIT_AUTHOR_EMAIL=bob@example.org GIT_COMMITTER_NAME=bob GIT_COMMITTER_EMAIL=bob@example.org \
			sh -ec $code
		set --local status_ $status
	popd
	return $status_
end

ok    "cp ~/bob.pub keydir/bob.pub" here $ga ( block_of $admin_book 4 )

# The chapter's change to gitolite.conf: a group of developers, used in website's rules.
#
sed --in-place \
	-e 's/^@gitofish-admins = alice$/&\n@website-devs    = alice bob/' \
	-e '/^repo website$/,$ s/= @gitofish-admins$/= @website-devs/' \
	$ga/conf/gitolite.conf

# Every line the chapter shows ("..." stands for the rest of the block) is in the file, in order.
#
set --local conf ( cat $ga/conf/gitolite.conf )
set --local at   1
set --local missing

for line in ( block_of $admin_book 5 | string match --invert --regex '^\s*(\.\.\.)?$' )
	set --local found ( contains --index -- $line $conf[$at..] )
	if test -n "$found"; set at ( math $at + $found ); else; set --append missing $line; end
end

eq    "gitolite.conf has the chapter's lines, in order" "$missing" ""

ok    "commit and push gitolite-admin" here $ga ( block_of $admin_book 6 )

set out ( as_bob $work "/usr/bin/ssh -F $work/ssh_config_bob gitcontent@server.example.org info" 2>&1 )
has   "bob: hello bob"                   "$out" "hello bob,"
has   "bob may write website"            "$out" ( printf ' R W\twebsite' )
hasnt "bob has no access to gitolite-admin" "$out" "gitolite-admin"

ok    "bob clones website" as_bob $work 'git clone gitcontent@server.example.org:website bob-website'
ok    "bob deploys"        as_bob $work/bob-website \
	'echo "<p>bob was here</p>" > bob.html' 'git add bob.html' 'git commit -m bob' 'git push origin deploy'
has   "bob's page is live" ( $vagrant curl --silent http://localhost/bob.html | string collect --allow-empty ) "bob was here"

nok   "bob can't rewind the deploy branch" as_bob $work/bob-website \
	'git reset --hard HEAD~1' 'git push --force origin deploy'
nok   "bob can't clone gitolite-admin" as_bob $work 'git clone gitcontent@server.example.org:gitolite-admin bob-ga'


echo "== gitolite-admin: adding a site"

ok    "1. create the group" here $work "ssh admin@server.example.org $groupadd"

begin; echo; block_of $admin_book 7; end >> $ga/conf/gitolite.conf

set out ( here $ga 'git commit -qam "blog"' 'git push' 2>&1 )
set --local pushed $status
test $pushed -eq 0; and echo "PASS  3. push gitolite-admin"; or begin; echo "FAIL  3. push gitolite-admin:"; printf '      %s\n' $out; set failures (math $failures + 1); end
hasnt "no runtime group refused"         "$out" "refus"
has   "content joined web-blog"          ( root id --name --groups content | string collect --allow-empty ) "web-blog"
has   "gitolite created blog"            ( here $work 'ssh gitcontent@server.example.org info' 2>&1 | string collect ) ( printf ' R W\tblog' )

ok    "5. the first push creates the site" here $work \
	'git init --quiet --initial-branch deploy blog' 'cd blog' 'echo blog > index.html' 'git add index.html' \
	'git commit --quiet -m blog' 'git push --quiet gitcontent@server.example.org:blog deploy'
eq    "the blog's tree belongs to web-blog" ( root stat --format %U:%G /srv/gitofish/blog ) "content:web-blog"
eq    "and its files too"                   ( root stat --format %U:%G:%a /srv/gitofish/blog/index.html ) "content:web-blog:640"


echo "== gitolite-admin: a repo used as a submodule"

begin; echo; block_of $admin_book 8; end >> $ga/conf/gitolite.conf
ok    "push gitolite-admin" here $ga 'git commit -qam "css"' 'git push --quiet'

ok    "the css repo gets a deploy branch" here $work \
	'git init --quiet --initial-branch deploy css' 'cd css' 'echo "h1 { color: red }" > style.css' \
	'git add style.css' 'git commit --quiet -m css' 'git push --quiet gitcontent@server.example.org:css deploy'

# alice's website: bob deployed since, so she merges his work first.
#
ok    "alice pulls bob's work" here $work/website 'git pull --quiet --no-rebase --no-edit live deploy'

ok    "git submodule add, as the submodules chapter says" here $work/website ( block_of $subs_book 1 )
ok    "commit and deploy it" here $work/website 'git commit --quiet -m "css submodule"' 'git push --quiet live deploy'
has   "the submodule's file is served" ( $vagrant curl --silent http://localhost/css/style.css | string collect --allow-empty ) "color: red"

echo "h1 { color: blue }" > $work/website/css/style.css
ok    "a change in the submodule, deployed as the chapter says" here $work/website ( block_of $subs_book 2 )
has   "the new version is served" ( $vagrant curl --silent http://localhost/css/style.css | string collect --allow-empty ) "color: blue"



# ---- /etc in git (book/src/admins/etc.md) ------------------------------------------------------

echo "== /etc in git"

set out ( here $work 'ssh gitetc@server.example.org info' 2>&1 )
has   "alice may write etc"            "$out" ( printf ' R W\tetc' )

ok    "clone /etc, as the chapter says" here $work ( block_of $etc_book 4 )
eq    "into a folder only alice reads" ( stat --format %a $work/server-etc ) 700
ok    "it has shadow"                  test -f $work/server-etc/shadow

ok    "a first change, pushed"         here $work ( block_of $etc_book 5 )

set --local motd ( string match --regex --groups-only '^echo "(.*)" > motd$' ( block_of $etc_book 5 ) )
eq    "the new motd is live"           ( root cat /etc/motd )                    "$motd"
eq    "with its owner and mode"        ( root stat --format %U:%G:%a /etc/motd ) "root:root:644"


rm -rf $work
echo
if test $failures -eq 0
	set_color --bold green; echo "The tutorial, the gitolite-admin examples and the etc chapter work as written."; set_color normal
else
	set_color --bold red; echo "$failures tutorial check(s) failed."; set_color normal
end
exit $failures
