#!/usr/bin/fish
#
# Checks, on the server, that the installer put in place what spec §3.3 and §5.4 say, and nothing
# more where that matters. Runs as root in the test VM, started by tests/vm/install-checks.fish.
#
# The expected values are written out here on purpose, from tests/vm/install.yml and the defaults of
# the spec, rather than read from the installer's configuration: the checks are an independent
# description of the result, not a second copy of the installer.
#
# Output: one line per check, `PASS …` or `FAIL …` with details. Exit status: the number of failures.

set --global failures 0


# check <description> <command…>: passes when the command succeeds.
#
function check --argument-names description
	set --local out ( $argv[2..] 2>&1 )
	if test $status -eq 0
		echo "PASS  $description"
	else
		echo "FAIL  $description"
		printf '      | %s\n' $out
		set failures ( math $failures + 1 )
	end
end


# refuse <description> <command…>: passes when the command fails.
#
function refuse --argument-names description
	set --local out ( $argv[2..] 2>&1 )
	if test $status -ne 0
		echo "PASS  $description"
	else
		echo "FAIL  $description (it succeeded)"
		printf '      | %s\n' $out
		set failures ( math $failures + 1 )
	end
end


# is <description> <actual> <expected>. Quote `actual` when it can have several lines (or none):
# end each command substitution with `| string collect --allow-empty`.
#
function is --argument-names description actual expected
	if test ( count $argv ) -ne 3
		echo "FAIL  $description"
		echo "      | test bug: expected 3 arguments, got "( count $argv )": $argv"
		set failures ( math $failures + 1 )
		return
	end
	if test "$actual" = "$expected"
		echo "PASS  $description"
	else
		echo "FAIL  $description"
		echo "      | expected: $expected"
		echo "      | actual:   $actual"
		set failures ( math $failures + 1 )
	end
end


# mode <path> <expected "mode owner:group">, for directories and files alike.
#
function mode --argument-names path expected
	is "$path is $expected" ( stat --format '%a %U:%G' $path 2>&1 | string collect --allow-empty ) $expected
end


# Run as a user, from / (a user's working directory must be accessible to it).
#
function as --argument-names user
	pushd /
	sudo --non-interactive --set-home --user=$user -- $argv[2..]
	set --local result $status
	popd
	return $result
end


set --local gl /usr/local/lib/gitolite
set --local gf /usr/local/lib/gitofish
set --local hh /home/gitcontent
set --local repos $hh/repositories

function gitolite_as_hosting_user
	as gitcontent /usr/local/lib/gitolite/src/gitolite $argv
end


echo "== Prerequisites (§3.3.1)"

# A function, because fish won't run the builtin `command` from a variable, as `check` does.
#
function installed
	command --query $argv
end

for cmd in git perl sudo sshd fish
	check "$cmd is installed" installed $cmd
end

set --local git_version ( git --version | string match --regex --groups-only '([0-9]+\.[0-9]+)' )[1]
is "git is at least 2.28" ( printf '%s\n' 2.28 $git_version | sort --version-sort | head -n 1 | string collect --allow-empty ) 2.28


echo "== Gitolite (§3.3.2)"

is    "gitolite is at the pinned commit"     ( git -C $gl rev-parse HEAD 2>&1 | string collect --allow-empty ) 782b05fece05e10f21ce2ed0ba308a8e23f151c2
mode  $gl                                    "750 root:gitolite"
is    "nothing in gitolite is accessible to others" ( find $gl -perm /o=rwx -not -type l | head -n 3 | string collect --allow-empty ) ""
is    "nothing in gitolite is writable by the group" ( find $gl -perm /g=w -not -type l | head -n 3 | string collect --allow-empty ) ""
is    "$gl/../../bin/gitolite links to gitolite" ( readlink /usr/local/bin/gitolite | string collect --allow-empty ) $gl/src/gitolite
check "the gitolite group exists"            getent group gitolite
refuse "others can't run gitolite"           as nobody $gl/src/gitolite version


echo "== gitofish files (§5.4)"

mode $gf                                                    "751 root:gitofish"
mode $gf/gitofish                                           "750 root:gitofish"
mode $gf/remote                                             "750 root:gitofish"
mode $gf/join-runtime-group                                 "700 root:root"
mode $gf/gitolite                                           "750 root:gitolite"
mode $gf/gitolite/hooks/common                              "750 root:gitolite"
mode $gf/gitolite/hooks/common/reference-transaction        "750 root:gitolite"
mode $gf/gitolite/triggers/gitofish-pre-git                 "750 root:gitolite"
mode $gf/gitolite/triggers/gitofish-post-compile            "750 root:gitolite"
mode $gf/gitolite/triggers/gitofish-post-git                "750 root:gitolite"

is "no placeholder is left in installed files" ( grep --recursive --binary-files=without-match --files-with-matches --extended-regexp '@[A-Z_]+@' $gf | string collect --allow-empty ) ""

if contains -- --binary $argv
	check  "the real binary runs"                as content $gf/gitofish --version
	refuse "it is not the placeholder"           grep --quiet 'Placeholder for the gitofish server binary' $gf/gitofish
else
	refuse "the placeholder binary refuses to work (fail closed)" as content $gf/gitofish pre-git
end

mode  /etc/gitofish                       "755 root:root"
refuse "no permission scripts (Q64)"      test -e /etc/gitofish/permissions
mode  /etc/gitofish/runtime-groups        "644 root:root"
is    "runtime group allowlist"            ( string match --invert --regex '^#' < /etc/gitofish/runtime-groups | string join ' ' | string collect --allow-empty ) "www-data web-*"
mode  /etc/gitofish/gitofish.yml          "640 root:gitofish"
check "server commits by content@gitofish" grep --quiet 'email: "content@gitofish"' /etc/gitofish/gitofish.yml
check "the default branch is deploy (Q66)" grep --quiet '^branch: "deploy"$' /etc/gitofish/gitofish.yml
is    "new repos start on deploy (Q66)"    ( as gitcontent git config --global init.defaultBranch | string collect --allow-empty ) deploy
check "the default parent of the git dirs" grep --quiet --extended-regexp '^git_dirs: +/var/lib/gitofish$' /etc/gitofish/gitofish.yml

refuse "no log file: gitofish logs to the journal (T2)" test -e /var/log/gitofish.log


echo "== Users (§5.4, T5, T6, T8)"

set --local hosting ( getent passwd gitcontent | string split : )
set --local owner   ( getent passwd content    | string split : )

check "gitcontent is a system user"         test $hosting[3] -lt 1000
is    "gitcontent's shell (sshd needs one)" "$hosting[7]" /bin/sh
is    "gitcontent's home"                   "$hosting[6]" $hh
mode  $hh                                   "700 gitcontent:gitcontent"
is    "gitcontent's groups"                 ( id --groups --name gitcontent | string split ' ' | sort | string join ' ' | string collect --allow-empty ) "gitcontent gitolite"

check "content is a system user"            test $owner[3] -lt 1000
is    "content can't log in"                "$owner[7]" ( command --search nologin )
is    "content has no home"                 "$owner[6]" /nonexistent
refuse "/nonexistent doesn't exist"         test -e /nonexistent
is    "content's groups"                    ( id --groups --name content | string split ' ' | sort | string join ' ' | string collect --allow-empty ) "content gitofish www-data"
check "content has no password"             string match --quiet --regex '^content:[!*]' ( getent shadow content )


echo "== Directories (§5.4, T3, T4)"

mode  /var/lib/gitofish                     "700 content:content"
mode  /srv/gitofish                         "711 content:content"
is    "/var/lib/gitofish is empty"          ( ls -A /var/lib/gitofish | string collect --allow-empty ) ""
is    "/srv/gitofish is empty"              ( ls -A /srv/gitofish | string collect --allow-empty ) ""
refuse "www-data can't list /srv/gitofish"  as www-data ls /srv/gitofish
refuse "www-data can't enter /var/lib/gitofish" as www-data ls /var/lib/gitofish


echo "== sudoers (§5.4, T1)"

mode   /etc/sudoers.d/gitofish              "440 root:root"
check  "sudoers validate"                   visudo --check --quiet
is     "no global Defaults (T1)"            ( grep --extended-regexp '^\s*Defaults\s' /etc/sudoers.d/gitofish | string collect --allow-empty ) ""
check  "gitcontent may run gitofish as content"     as gitcontent sudo --non-interactive --list --user=content $gf/gitofish
refuse "gitcontent may not run anything else as content" as gitcontent sudo --non-interactive --list --user=content /bin/sh
refuse "gitcontent may not become root"     as gitcontent sudo --non-interactive --list --user=root /bin/sh
is     "only SSH_ORIGINAL_COMMAND and SSH_CONNECTION pass through sudo (T1, X-11)" ( grep --count GIT_PROTOCOL /etc/sudoers.d/gitofish | string collect --allow-empty ) 0
check  "content may run gitolite-shell as gitcontent" as content sudo --non-interactive --list --user=gitcontent $gl/src/gitolite-shell content
refuse "content may not use another gitolite name" as content sudo --non-interactive --list --user=gitcontent $gl/src/gitolite-shell admin
refuse "content may not run a shell as gitcontent" as content sudo --non-interactive --list --user=gitcontent /bin/sh
refuse "content may not become root"        as content sudo --non-interactive --list --user=root /bin/sh
is     "content has no root command (Q64)"  ( grep --count "^content .*(root)" /etc/sudoers.d/gitofish | string collect --allow-empty ) 0
check  "gitcontent may run join-runtime-group as root" as gitcontent sudo --non-interactive --list --user=root $gf/join-runtime-group website
refuse "content may not run join-runtime-group"     as content sudo --non-interactive --list --user=root $gf/join-runtime-group website
refuse "www-data may not sudo"              as www-data sudo --non-interactive --list


echo "== Gitolite instance (§3.3.4, §91 X-9)"

mode  $hh/.gitolite.rc                      "600 gitcontent:gitcontent"
is    "UMASK is 0077"                       ( gitolite_as_hosting_user query-rc UMASK | string collect --allow-empty ) 63
is    "LOCAL_CODE"                          ( gitolite_as_hosting_user query-rc LOCAL_CODE | string collect --allow-empty ) $gf/gitolite
is    "GIT_CONFIG_KEYS"                     ( gitolite_as_hosting_user query-rc GIT_CONFIG_KEYS | string collect --allow-empty ) 'uploadpack\.allowAnySHA1InWant'
check "PRE_GIT runs gitofish-pre-git"       string match --quiet '*gitofish-pre-git*' -- ( gitolite_as_hosting_user query-rc PRE_GIT )
check "POST_GIT runs gitofish-post-git"     string match --quiet '*gitofish-post-git*' -- ( gitolite_as_hosting_user query-rc POST_GIT )
check "POST_COMPILE runs gitofish-post-compile" string match --quiet '*gitofish-post-compile*' -- ( gitolite_as_hosting_user query-rc POST_COMPILE )
check "POST_COMPILE still updates the SSH keys" string match --quiet '*ssh-authkeys*' -- ( gitolite_as_hosting_user query-rc POST_COMPILE )

for repo in gitolite-admin website css
	mode $repos/$repo.git                   "700 gitcontent:gitcontent"
	is   "$repo: reference-transaction hook is gitofish's" ( readlink $repos/$repo.git/hooks/reference-transaction | string collect --allow-empty ) $gf/gitolite/hooks/common/reference-transaction
end

for repo in website css
	is "$repo: HEAD is the deploy branch (§91 X-5)"     ( as gitcontent git -C $repos/$repo.git symbolic-ref HEAD | string collect --allow-empty ) refs/heads/deploy
	is "$repo: uploadpack.allowAnySHA1InWant (P8)"      ( as gitcontent git -C $repos/$repo.git config --get uploadpack.allowAnySHA1InWant | string collect --allow-empty ) true
end

is "website: GTF_TREE"            ( gitolite_as_hosting_user git-config website gitolite-options.ENV.GTF_TREE | string collect --allow-empty ) /srv/gitofish/website
is "website: GTF_GITDIR"          ( gitolite_as_hosting_user git-config website gitolite-options.ENV.GTF_GITDIR | string collect --allow-empty ) /var/lib/gitofish/website.git
is "website: GTF_BRANCH"          ( gitolite_as_hosting_user git-config website gitolite-options.ENV.GTF_BRANCH | string collect --allow-empty ) deploy
is "website: GTF_RUNTIME_GROUP"   ( gitolite_as_hosting_user git-config website gitolite-options.ENV.GTF_RUNTIME_GROUP | string collect --allow-empty ) www-data
is "website: GTF_REMOVE_DOT_GIT"  ( gitolite_as_hosting_user git-config website gitolite-options.ENV.GTF_REMOVE_DOT_GIT | string collect --allow-empty ) false
refuse "css has no tree (only a submodule)" gitolite_as_hosting_user git-config css gitolite-options.ENV.GTF_TREE

is    "gitolite-admin holds the conf and the admin key (or the first push locks the admin out)" \
	( as gitcontent git -C $repos/gitolite-admin.git ls-tree -r --name-only HEAD | string join ' ' | string collect --allow-empty ) "conf/gitolite.conf keydir/admin.pub"
is    "nothing is left uncommitted in ~/.gitolite" \
	( as gitcontent env GIT_WORK_TREE=$hh/.gitolite git -C $repos/gitolite-admin.git status --porcelain --untracked-files=all -- conf/gitolite.conf keydir | string collect --allow-empty ) ""

check "the admin key is in authorized_keys"        grep --quiet 'gitolite-shell admin"' $hh/.ssh/authorized_keys
is    "no other key is in authorized_keys (T6)"    ( grep --count gitolite-shell $hh/.ssh/authorized_keys | string collect --allow-empty ) 1


echo "== Access rules (§3.4)"

for repo in website css

	check  "$repo: admin may push the deploy branch"            gitolite_as_hosting_user access -q $repo admin   W refs/heads/deploy
	refuse "$repo: admin may not rewind the deploy branch (P4)" gitolite_as_hosting_user access -q $repo admin   + refs/heads/deploy
	refuse "$repo: admin may not delete the deploy branch"      gitolite_as_hosting_user access -q $repo admin   D refs/heads/deploy
	check  "$repo: admin may rewind other branches"             gitolite_as_hosting_user access -q $repo admin   + refs/heads/feature
	check  "$repo: content may rewind the deploy branch (P3)"   gitolite_as_hosting_user access -q $repo content + refs/heads/deploy
	refuse "$repo: content may not push other branches"         gitolite_as_hosting_user access -q $repo content W refs/heads/feature
	refuse "$repo: strangers may not read"                      gitolite_as_hosting_user access -q $repo nobody  R any

end

check  "gitolite-admin: admin may push"                         gitolite_as_hosting_user access -q gitolite-admin admin W refs/heads/master
refuse "gitolite-admin: content may not read"                   gitolite_as_hosting_user access -q gitolite-admin content R any


echo "== The file owner reaches gitolite without SSH (T6)"

set --local tmp ( mktemp --directory )
chown content $tmp

check "content can ls-remote website through the remote wrapper" \
	as content git -c core.sshCommand=$gf/remote -c protocol.version=0 ls-remote gitolite:website

check "content can ls-remote css (a submodule repo)" \
	as content git -c core.sshCommand=$gf/remote -c protocol.version=0 ls-remote gitolite:css

refuse "content can't read gitolite-admin through it" \
	as content git -c core.sshCommand=$gf/remote -c protocol.version=0 ls-remote gitolite:gitolite-admin

rm -rf $tmp


echo "== join-runtime-group (§5.4, Q55)"

check  "website: content joins www-data (already a member)"   as gitcontent sudo --non-interactive $gf/join-runtime-group website
refuse "css: refused, it has no runtime group"                   as gitcontent sudo --non-interactive $gf/join-runtime-group css
refuse "refused: not a repo name"                                as gitcontent sudo --non-interactive $gf/join-runtime-group ../website
refuse "refused: two arguments"                                  as gitcontent sudo --non-interactive $gf/join-runtime-group website css


exit $failures
