#!/usr/bin/fish
#
# Server side of the phase 1 installer (spec §3.3). Runs as root on the server.
#
# gitofish-install.fish (on the dev machine) uploads a stage directory and runs:
#
#   sudo fish <stage>/server/install.fish <stage>
#
# The stage holds:
#
#   config.fish   the validated configuration (installer/lib/config.py), `gtf_…` variables
#   keydir/       the admins' public keys, named <admin>.pub
#   files/        the files to install (installer/files), with @PLACEHOLDERS@
#   binary        the gitofish server binary, if the configuration names one
#
# On a server without gitofish, every step refuses to overwrite what it would create, rather than guess
# what to keep. On an installed one (spec §3.6, gtf_installed), the installer upgrades: it rewrites its
# own files, applies what may change, adds a module the server doesn't have yet. config.py has refused
# what can't change already.


# Pinned gitolite (spec §3.3, Q18). The commit is checked, not only the tag, because a tag can be
# moved. Updating means: read the gitolite changelog, change both lines, run the VM tests.
#
set --global gitolite_url    https://github.com/sitaramc/gitolite
set --global gitolite_tag    v3.6.15
set --global gitolite_commit 782b05fece05e10f21ce2ed0ba308a8e23f151c2

# The deploy step (P8) needs git's reference-transaction hook.
#
set --global git_min_version 2.28


set --global stage $argv[1]

if not test -f "$stage/config.fish"

	echo "usage: install.fish <stage dir>" >&2
	exit 2

end

source $stage/config.fish

# The stage holds the configuration (a notify token, maybe): gone when this ends, however it ends. The
# installer on the admin's machine removes it too, unless its connection dropped (spec §6.9 I5).
#
function remove_stage --on-event fish_exit
	rm -rf $stage
end

# A module this run installs for the first time.
#
set --global new_content false
set --global new_etc     false

test $gtf_content = true; and test $gtf_had_content != true; and set new_content true
test $gtf_etc     = true; and test $gtf_had_etc     != true; and set new_etc     true

# The install record (spec §3.6), and the file that stops operations while the installer upgrades: in
# /run, so that the etc repo doesn't track it, and a reboot during an upgrade doesn't leave it.
#
set --global record      /etc/gitofish/installed.yml
set --global maintenance /run/gitofish-maintenance

# Every file the installer wrote in this run: their hashes go into the record.
#
set --global written

# The record as this run keeps it up to date (spec §6.9): from the start, `state: installing`, what the
# run creates as it creates it, and the hash of every file as it is written. A run that stops is
# finished by running the installer again, which accepts what the record says this install created.
#
set --global rec_files   $gtf_record_file
set --global rec_hashes  $gtf_record_hash
set --global rec_created $gtf_record_created
set --global rec_adding

test $new_content = true; and set --append rec_adding content
test $new_etc     = true; and set --append rec_adding etc


# ---------------------------------------------------------------------------------------------
# Helpers
# ---------------------------------------------------------------------------------------------

function title
	set_color --bold yellow
	echo -e "\n λ $argv"
	set_color normal
end


function die
	set_color --bold red
	echo -e "\n ◉ install failed: $argv" >&2
	set_color normal
	exit 1
end


# Run a command as another user, from a directory it may enter. --set-home because gitolite finds its
# configuration through $HOME.
#
function as_user --argument-names user
	pushd /
	sudo --non-interactive --set-home --user=$user -- $argv[2..]
	set --local result $status
	popd
	return $result
end


# Fill in the @PLACEHOLDERS@ of a file from installer/files and install it. The values that differ
# between the instances come from the tpl_ variables: see `instance`.
#
# usage: install_template <source> <destination> <owner:group> <mode>
#
function install_template --argument-names source destination owner mode

	set --local text ( string collect < $source )

	set text ( string replace --all @GITOFISH_DIR@ $gtf_path_gitofish  $text )
	set text ( string replace --all @GITOLITE_DIR@ $gtf_path_gitolite  $text )
	# Quoted: an unset value must not shift the arguments. It can only be unset where the template
	# doesn't use it; the check below catches the rest.
	#
	for placeholder in HOSTING_USER:"$tpl_hosting_user" FILE_OWNER:"$tpl_file_owner" CONFIG:"$tpl_config"

		set --local name  ( string split --max 1 : $placeholder )[1]
		set --local value ( string split --max 1 : $placeholder )[2]

		string match --quiet -- "*@$name@*" $text; and test -z "$value"; and die "$source: no value for @$name@"

		set text ( string replace --all -- "@$name@" "$value" $text )

	end

	string match --quiet --regex '@[A-Z_]+@' -- $text; and die "$source: unknown placeholder left"

	set --local tmp ( mktemp )
	printf '%s\n' $text > $tmp
	put $tmp $destination $owner $mode
	rm $tmp

end


# Install a file the installer owns: written next to its destination and renamed into place, so that
# nothing ever runs half a file (spec §3.6). It goes into the install record.
#
# usage: put <source> <destination> <owner:group> <mode>
#
function put --argument-names source destination owner mode

	set --local new $destination.gitofish-new

	install --owner=( string split : $owner )[1] --group=( string split : $owner )[2] --mode=$mode $source $new
	and mv --force --no-target-directory $new $destination
	or begin
		rm --force $new
		die "installing $destination"
	end

	contains -- $destination $written; or set --append --global written $destination

	# Its hash, now: a run that stops after this file doesn't find it "changed by hand" (spec §6.9 I4).
	#
	set --local hash ( sha256sum $destination | string split --fields 1 ' ' )
	set --local i    ( contains --index -- $destination $rec_files )

	if test -n "$i"
		set rec_hashes[$i] $hash
	else
		set --append --global rec_files  $destination
		set --append --global rec_hashes $hash
	end

	save_record

end


# Lines into a file the installer owns, through `put`.
#
# usage: put_lines <destination> <owner:group> <mode> <lines…>
#
function put_lines --argument-names destination owner mode

	set --local tmp ( mktemp )
	printf '%s\n' $argv[4..] > $tmp
	put $tmp $destination $owner $mode
	rm $tmp

end


# The record of a run in progress (spec §6.9): written before the first change, and again after each.
# Written in place of the record (temporary file, renamed): never through `put`, which calls it.
#
function save_record

	set --local lines \
		"# Written by the gitofish installer (spec §3.6, §6.9): a run in progress. Its next run reads it:" \
		"# don't edit." \
		"" \
		"state: installing" \
		"base: $gtf_installed" \
		"installer: \"$gtf_record_installer\"" \
		"binary: \"$gtf_record_binary\"" \
		"adding: [ "( string join ', ' -- $rec_adding )" ]" \
		"" \
		"config: $gtf_record_config" \
		"" \
		"created:"

	for item in $rec_created
		set --append lines "  - \"$item\""
	end

	set --append lines "files:"

	for i in ( seq ( count $rec_files ) )
		set --append lines "  \"$rec_files[$i]\": \"$rec_hashes[$i]\""
	end

	printf '%s\n' $lines > $record.gitofish-new
	and chmod 0600 $record.gitofish-new
	and mv --force --no-target-directory $record.gitofish-new $record
	or die "writing $record"

end


# Whether this install created `item` ("user gitcontent", "group gitolite", "dir /var/lib/gitofish"),
# according to the record: a run that stopped did, and this one may take it over.
#
function ours --argument-names item
	contains -- $item $rec_created
end


# Write down that this install creates `item`, before it does: a run that stops in the middle of
# creating it still owns it.
#
function claim --argument-names item
	ours $item; and return 0
	set --append --global rec_created $item
	save_record
end


# A file this install wrote (its hash is in the record).
#
function our_file --argument-names file
	contains -- $file $rec_files
end


# The instance the templates are filled in for: content or etc.
#
function instance --argument-names which

	switch $which

		case content
			set --global tpl_hosting_user $gtf_hosting_user
			set --global tpl_file_owner   $gtf_file_owner
			set --global tpl_config       /etc/gitofish/gitofish.yml

		case etc
			set --global tpl_hosting_user $gtf_etc_hosting_user
			set --global tpl_file_owner   root
			set --global tpl_config       /etc/gitofish/etc.yml

	end

end


# Create a system group, refusing if it exists: it would mean that the installer ran before, or that
# the name is taken by something else, whose members we would then trust.
#
function new_group --argument-names group
	if getent group $group > /dev/null
		ours "group $group"; and return 0
		die "group '$group' exists already (it is not gitofish's: there is no install record)"
	end
	claim "group $group"
	groupadd --system $group; or die "groupadd $group"
end


# ---------------------------------------------------------------------------------------------
# Steps
# ---------------------------------------------------------------------------------------------

function step_prerequisites

	title "Prerequisites"

	# The package manager is detected, not configured (spec §3.2). Only apt is tested (spec §4.2).
	#
	set --local packages git perl sudo openssh-server

	if command --query apt-get

		set --export DEBIAN_FRONTEND noninteractive
		apt-get --quiet update > /dev/null                                ; or die "apt-get update"
		apt-get --quiet --assume-yes install $packages > /dev/null        ; or die "apt-get install $packages"

	else if command --query dnf

		dnf --assumeyes --quiet install $packages                         ; or die "dnf install $packages"

	else

		die "no supported package manager found (apt-get, dnf)"

	end

	# Not called `version`: that is one of fish's own variables.
	#
	set --local git_version ( git --version | string match --regex --groups-only '([0-9]+\.[0-9]+(\.[0-9]+)?)' )[1]

	test ( printf '%s\n' $git_min_version $git_version | sort --version-sort | head -n 1 ) = $git_min_version
	or die "git $git_version is too old, gitofish needs at least $git_min_version (reference-transaction hook)"

	echo "git $git_version"


	# The host name ends up in the default email of server commits (spec §3.2, Q50). It is not set
	# on the server: the installer doesn't rename machines.
	#
	test -n "$gtf_host_name"; or set --global gtf_host_name ( hostname )
	test -n "$gtf_identity_email"; or set --global gtf_identity_email $gtf_file_owner@$gtf_host_name
	test -n "$gtf_etc_identity_email"; or set --global gtf_etc_identity_email root@$gtf_host_name

end


function step_groups

	title "Groups: $gtf_group_gitolite, $gtf_group_gitofish"

	if test $gtf_installed = true

		for group in $gtf_group_gitolite $gtf_group_gitofish
			getent group $group > /dev/null; or die "group '$group' is gone: the server isn't as the installer left it"
		end

	else

		new_group $gtf_group_gitolite
		new_group $gtf_group_gitofish

	end

	# Runtime groups belong to the web stack (php-fpm pools etc.), not to gitofish: they must exist. Only
	# for a content module this run installs: after that, repos are gitolite-admin's (§3.6).
	#
	test $new_content = true; or return 0

	for group in ( string match --invert '' -- $gtf_repo_runtime_group | sort --unique )
		getent group $group > /dev/null; or die "runtime group '$group' does not exist: create it first (it belongs to the web stack)"
	end

end


function step_gitolite

	title "Gitolite $gitolite_tag into $gtf_path_gitolite"

	set --local commit

	if test $gtf_installed = true

		test -d $gtf_path_gitolite/.git; or die "$gtf_path_gitolite is gone: the server isn't as the installer left it"

		# Installed already, at the pin: nothing to do but the permissions below. Otherwise fetch the
		# pinned tag (spec §3.6); `gitolite setup` runs for each instance later.
		#
		if test ( git -C $gtf_path_gitolite rev-parse HEAD ) = $gitolite_commit

			set commit $gitolite_commit
			echo "at $gitolite_commit already"

		else

			git -C $gtf_path_gitolite fetch --quiet --force origin "refs/tags/$gitolite_tag:refs/tags/$gitolite_tag"
			or die "fetching gitolite $gitolite_tag"

			set commit ( git -C $gtf_path_gitolite rev-parse "$gitolite_tag^{commit}" )
			echo "upgrading to $gitolite_tag"

		end

	else

		# A clone of a run that stopped: cloned again.
		#
		if test -e $gtf_path_gitolite
			ours "dir $gtf_path_gitolite"; or die "$gtf_path_gitolite exists already"
			rm -rf $gtf_path_gitolite
		end

		claim "dir $gtf_path_gitolite"
		git clone --quiet --no-checkout $gitolite_url $gtf_path_gitolite              ; or die "cloning gitolite"

		set commit ( git -C $gtf_path_gitolite rev-parse "$gitolite_tag^{commit}" )

	end

	test "$commit" = $gitolite_commit
	or die "gitolite tag $gitolite_tag points to $commit, expected $gitolite_commit"

	git -C $gtf_path_gitolite -c advice.detachedHead=false checkout --quiet $gitolite_commit ; or die "checking out gitolite"

	# Gitolite's own installer only writes a VERSION file and the symlink $bin/gitolite.
	#
	$gtf_path_gitolite/install -ln $gtf_path_bin                                      ; or die "gitolite install"

	# Only the gitolite group (the hosting users) may run or even read it (spec §5.4).
	#
	chown --recursive root:$gtf_group_gitolite $gtf_path_gitolite                     ; or die chown
	chmod --recursive u=rwX,g=rX,o=                $gtf_path_gitolite                 ; or die chmod

end


function step_gitofish

	title "gitofish into $gtf_path_gitofish"

	test $gtf_installed = true; or not test -e $gtf_path_gitofish; or ours "dir $gtf_path_gitofish"; or die "$gtf_path_gitofish exists already"
	test $gtf_installed = true; or claim "dir $gtf_path_gitofish"

	set --local gf $gtf_path_gitofish
	set --local g  $gtf_group_gitofish
	set --local gl $gtf_group_gitolite

	# 0751: the hosting users are not in the gitofish group, but must reach gitolite/ below.
	#
	install --directory --owner=root --group=$g --mode=0751 $gf                       ; or die "mkdir $gf"

	if test -n "$gtf_binary"

		put $stage/binary $gf/gitofish root:$g 0750

	else

		echo "No binary configured: installing the placeholder, which refuses every operation."
		install_template $stage/files/gitofish-placeholder $gf/gitofish root:$g 0750

	end



	# /etc/gitofish: the runtime group allowlist for join-runtime-group. (Permissions come from each
	# repo's .gitofish.yml, applied without root: spec Q64.)
	#
	# Created at the start, for the record (`step_begin`).
	#
	put_lines /etc/gitofish/runtime-groups root:root 0644 \
		"# Groups the file owner may join (exact names or globs), see join-runtime-group." $gtf_runtime_groups

end


# The files of one gitolite instance in the gitofish dir: its remote wrapper, and its LOCAL_CODE (the
# hook and triggers), which its hosting user runs. Call `instance` first.
#
# usage: local_code <LOCAL_CODE dir name> <remote wrapper name> <group of the remote wrapper>
#
function local_code --argument-names dir remote remote_group

	set --local gf $gtf_path_gitofish/$dir
	set --local gl $gtf_group_gitolite

	install_template $stage/files/remote $gtf_path_gitofish/$remote root:$remote_group 0750

	install --directory --owner=root --group=$gl --mode=0750 $gf $gf/hooks $gf/hooks/common $gf/triggers
	or die "mkdir $gf"

	install_template $stage/files/gitolite/hooks/common/reference-transaction $gf/hooks/common/reference-transaction root:$gl 0750
	install_template $stage/files/gitolite/triggers/gitofish-pre-git          $gf/triggers/gitofish-pre-git          root:$gl 0750
	install_template $stage/files/gitolite/triggers/gitofish-post-compile     $gf/triggers/gitofish-post-compile     root:$gl 0750
	install_template $stage/files/gitolite/triggers/gitofish-post-git         $gf/triggers/gitofish-post-git         root:$gl 0750

	# The periodic check's script (spec §9.1). Installed with the rest: only the timer is opt in.
	#
	install_template $stage/files/gitolite/watch                              $gf/watch                              root:$gl 0750

end


function step_content_gitofish

	title "Content module: gitolite code"

	instance content
	local_code gitolite remote $gtf_group_gitofish

	# Only root runs it (through sudo), nobody else needs to read it.
	#
	install_template $stage/files/join-runtime-group $gtf_path_gitofish/join-runtime-group root:root 0700

end


function step_sudoers

	title "sudoers"

	set --local file /etc/sudoers.d/gitofish

	test $new_content = true; and test -e $file; and not our_file $file; and die "$file exists already"

	set --local hu $gtf_hosting_user
	set --local fo $gtf_file_owner
	set --local gf $gtf_path_gitofish
	set --local shell $gtf_path_gitolite/src/gitolite-shell

	# No global Defaults (spec §5.3 T1): env_keep is scoped to the one command that needs it.
	#
	set --local text \
		"# Generated by the gitofish installer, see spec §5.4." \
		"" \
		"# The gitolite triggers and hooks run gitofish as the file owner. Arguments only, no environment." \
		"#" \
		"$hu ALL = ($fo) NOPASSWD: $gf/gitofish" \
		"" \
		"# The file owner talks to gitolite without SSH, under its fixed gitolite name (T6)." \
		"# gitolite-shell needs these two variables, which sshd would provide (§91 X-1)." \
		"#" \
		"Defaults!$shell env_keep += \"SSH_ORIGINAL_COMMAND SSH_CONNECTION\"" \
		"$fo ALL = ($hu) NOPASSWD: $shell $fo" \
		"" \
		"# Join the runtime group of a repo, from gitolite's POST_COMPILE trigger; the helper validates" \
		"# everything itself (Q55). The file owner has no root command." \
		"#" \
		"$hu ALL = (root) NOPASSWD: $gf/join-runtime-group *"

	# Check before it is put in place: a broken sudoers file can lock everyone out (F-13).
	#
	set --local tmp ( mktemp )
	printf '%s\n' $text > $tmp

	visudo --check --quiet --file=$tmp > /dev/null; or die "the generated sudoers file does not validate: $tmp"

	put $tmp $file root:root 0440
	rm $tmp

end


function step_content_users

	title "Content module: users $gtf_hosting_user and $gtf_file_owner"

	for user in $gtf_hosting_user $gtf_file_owner
		getent passwd $user > /dev/null; and not ours "user $user"; and die "user '$user' exists already"
	end

	# The hosting user runs gitolite. It needs a real shell: sshd runs gitolite-shell through it.
	#
	if not getent passwd $gtf_hosting_user > /dev/null
		claim "user $gtf_hosting_user"
		claim "dir $gtf_hosting_home"
		useradd --system --create-home --home-dir $gtf_hosting_home --shell /bin/sh \
			--groups $gtf_group_gitolite $gtf_hosting_user                              ; or die "useradd $gtf_hosting_user"
	end

	chmod 0700 $gtf_hosting_home                                                       ; or die "chmod $gtf_hosting_home"

	# Repos the admin adds later in gitolite-admin start with HEAD on the instance's deploy branch
	# (Q66). It also keeps git's hint about the default branch name out of every such push.
	#
	as_user $gtf_hosting_user git config --global init.defaultBranch $gtf_branch       ; or die "init.defaultBranch"


	# The file owner never logs in (T5), has no home, no ssh key (T6) and no .gitconfig (T8). It is
	# in the runtime groups of the repos so that it can give trees to them (spec §5.4).
	#
	set --local groups $gtf_group_gitofish ( string match --invert '' -- $gtf_repo_runtime_group | sort --unique )
	set --local nologin ( command --search nologin ); or die "nologin not found"

	if getent passwd $gtf_file_owner > /dev/null
		usermod --append --groups ( string join , $groups ) $gtf_file_owner             ; or die "usermod $gtf_file_owner"
	else
		claim "user $gtf_file_owner"
		useradd --system --no-create-home --home-dir /nonexistent --shell $nologin \
			--groups ( string join , $groups ) $gtf_file_owner                           ; or die "useradd $gtf_file_owner"
	end


	# The parents of the git dirs and the trees (spec §5.4):
	#
	# - git dirs: only the file owner. This, not the umask, is what keeps the history away from the
	#   runtime users (§91 X-7).
	# - trees: others may traverse to their own tree, but not list which trees exist.
	#
	for dir in $gtf_path_git_dirs $gtf_path_trees
		test -e $dir; and not ours "dir $dir"; and die "$dir exists already"
		claim "dir $dir"
	end

	install --directory --owner=$gtf_file_owner --group=$gtf_file_owner --mode=0700 $gtf_path_git_dirs ; or die "mkdir $gtf_path_git_dirs"
	install --directory --owner=$gtf_file_owner --group=$gtf_file_owner --mode=0711 $gtf_path_trees    ; or die "mkdir $gtf_path_trees"

end


function step_content_gitolite

	title "Content module: gitolite instance of $gtf_hosting_user"

	gitolite_instance $gtf_hosting_user $gtf_hosting_home gitolite keydir gitolite_conf $gtf_admin_name


	# HEAD of the bare repos: gitolite creates them pointing at master. Clones of a repo that only
	# has a deploy branch would check out nothing (§91 X-5).
	#
	for i in ( seq ( count $gtf_repo_name ) )

		as_user $gtf_hosting_user git -C $gtf_hosting_home/repositories/$gtf_repo_name[$i].git symbolic-ref HEAD refs/heads/$gtf_repo_branch[$i]
		or die "setting HEAD of $gtf_repo_name[$i]"

	end

end


# A gitolite instance: its rc, its admins' keys and initial gitolite.conf, `gitolite setup`.
#
# usage: gitolite_instance <hosting user> <home> <LOCAL_CODE dir name> <stage keydir> <conf function> <admins…>
#
function gitolite_instance --argument-names hu home code keydir conf

	set --local admins $argv[6..]

	# gitolite logs every command, also print-default-rc, and gives up without its logs dir.
	#
	install --directory --owner=$hu --group=$hu --mode=0700 $home/.gitolite $home/.gitolite/logs $home/.gitolite/conf $home/.gitolite/keydir
	or die "mkdir $home/.gitolite"

	gitolite_rc $hu $home $code


	# The initial gitolite.conf and the admins' keys. gitolite setup keeps an existing conf and
	# commits it, with the keydir, into the gitolite-admin repo. After that, gitolite-admin is the
	# configuration (spec §3.4, Q52).
	#
	set --local tmp

	for admin in $admins
		install --owner=$hu --group=$hu --mode=0600 $stage/$keydir/$admin.pub $home/.gitolite/keydir/$admin.pub
		or die "installing the key of $admin"
	end

	set tmp ( mktemp )
	$conf > $tmp
	install --owner=$hu --group=$hu --mode=0600 $tmp $home/.gitolite/conf/gitolite.conf; or die "writing gitolite.conf"
	rm $tmp

	as_user $hu $gtf_path_gitolite/src/gitolite setup > /dev/null; or die "gitolite setup"

	# gitolite setup commits keydir only with `-pk`, which takes a single key. Without the keys in
	# gitolite-admin, the admins' first push to it would remove their keys from authorized_keys and
	# lock them out. So commit keydir the way setup does: ~/.gitolite is the work tree.
	#
	set --local git_admin env GIT_WORK_TREE=$home/.gitolite git -C $home/repositories/gitolite-admin.git

	as_user $hu $git_admin add keydir                                                  ; or die "git add keydir"

	# Committed by a run that stopped after it: nothing to commit.
	#
	as_user $hu $git_admin diff --cached --quiet
	or as_user $hu $git_admin commit --quiet --message "gitofish install: admin keys" > /dev/null
	or die "committing keydir to gitolite-admin"


	rc_in_effect $hu $code

end


# gitolite's rc (spec §3.3 step 7), written again on every run (§3.6).
#
# usage: gitolite_rc <hosting user> <home> <LOCAL_CODE dir name>
#
function gitolite_rc --argument-names hu home code

	# The rc file: gitolite's own default of the pinned version, with exactly these edits. Each edit
	# must apply, so that a gitolite update that changes the default can't silently skip one.
	#
	set --local text ( as_user $hu $gtf_path_gitolite/src/gitolite print-default-rc ); or die "print-default-rc"

	# Replace the one line that matches `pattern` by the given lines.
	#
	function rc_edit --no-scope-shadowing --argument-names what pattern

		set --local found
		for i in ( seq ( count $text ) )
			string match --quiet --regex -- $pattern $text[$i]; and set --append found $i
		end

		test ( count $found ) -eq 1; or die "rc: expected exactly one line to change for $what, found "( count $found )

		set text $text[1..( math $found - 1 )] $argv[3..] $text[( math $found + 1 )..]
	end

	# UMASK 0077 is the default: bare repos stay private to the hosting user. Check, don't assume.
	#
	string match --quiet --regex '^\s*UMASK\s*=>\s*0077,' -- $text; or die "rc: the default UMASK is not 0077 any more"

	# Let gitolite.conf set this one git config key, needed to fetch a commit by hash (P8).
	#
	rc_edit "GIT_CONFIG_KEYS" '^\s*GIT_CONFIG_KEYS\s*=>' \
		"    GIT_CONFIG_KEYS => 'uploadpack\\.allowAnySHA1InWant',"

	# LOCAL_CODE: where gitolite finds our hooks (linked into every repo) and triggers. Then the
	# triggers themselves: before and after every git operation. This replaces the commented
	# LOCAL_CODE example of the default rc.
	#
	rc_edit "LOCAL_CODE" '^\s*# LOCAL_CODE\s*=>\s*"\$rc\{GL_ADMIN_BASE\}/local",' \
		"    LOCAL_CODE => '$gtf_path_gitofish/$code'," \
		"    PRE_GIT    => [ 'gitofish-pre-git'  ]," \
		"    POST_GIT   => [ 'gitofish-post-git' ]," \
		"    POST_COMPILE => [ 'gitofish-post-compile' ],"

	put_lines $home/.gitolite.rc $hu:$hu 0600 $text

end


# The rc must really be in effect.
#
function rc_in_effect --argument-names hu code

	test ( as_user $hu $gtf_path_gitolite/src/gitolite query-rc LOCAL_CODE ) = $gtf_path_gitofish/$code
	or die "gitolite does not use LOCAL_CODE $gtf_path_gitofish/$code"

end


# An instance installed before, upgraded (spec §3.6): its rc again, and `gitolite setup`, which installs
# gitolite's hooks and ours in every repo again, for a new gitolite or new hooks.
#
# usage: gitolite_upgrade <hosting user> <home> <LOCAL_CODE dir name>
#
function gitolite_upgrade --argument-names hu home code

	gitolite_rc $hu $home $code

	as_user $hu $gtf_path_gitolite/src/gitolite setup > /dev/null; or die "gitolite setup ($hu)"

	rc_in_effect $hu $code

end


# The initial gitolite.conf (spec §3.4). The admin changes it later through gitolite-admin; gitofish
# then only warns about broken rules (Q52).
#
function gitolite_conf

	set --local admins @gitofish-admins

	echo "# Initial configuration written by the gitofish installer. From now on, edit it in gitolite-admin."
	echo "#"
	echo "# For every repo gitofish deploys (and every repo used as one of its submodules), keep the access"
	echo "# rules as they are, apart from who the developers are: see the gitofish book, \"Repos and"
	echo "# developers: gitolite-admin\". gitofish warns on a push to gitolite-admin that breaks them."
	echo
	echo "$admins = $gtf_admin_name"
	echo
	echo "repo gitolite-admin"
	echo "    RW+ = $admins"

	for i in ( seq ( count $gtf_repo_name ) )

		set --local branch "refs/heads/$gtf_repo_branch[$i]\$"

		echo
		echo "repo $gtf_repo_name[$i]"
		echo
		echo "    # Developers: fast-forward and merge on the deploy branch, never rewind or delete it (P4)."
		echo "    # The file owner: may rewind it, because the deployed files are the truth (P3)."
		echo "    #"
		echo "    RWCM    $branch = $admins"
		echo "    RW+C    $branch = $gtf_file_owner"
		echo "    -       $branch = @all"
		echo "    RW+CDM            = $admins"
		echo "    option  deny-rules = 1"
		echo
		echo "    # The deploy step fetches the pushed commit by hash before any ref points to it (P8)."
		echo "    #"
		echo "    config  uploadpack.allowAnySHA1InWant = true"

		if test $gtf_repo_deploy[$i] = true

			echo
			echo "    option  ENV.GTF_TREE           = $gtf_repo_tree[$i]"
			echo "    option  ENV.GTF_GITDIR         = $gtf_repo_git_dir[$i]"
			echo "    option  ENV.GTF_BRANCH         = $gtf_repo_branch[$i]"
			echo "    option  ENV.GTF_RUNTIME_GROUP  = $gtf_repo_runtime_group[$i]"
			echo "    option  ENV.GTF_REMOVE_DOT_GIT = $gtf_repo_remove_dot_git[$i]"

		end

	end

end


# The server's own configuration, for the gitofish binary: what it needs and gitolite doesn't tell it.
# Readable by the file owner (gitofish group), which runs the binary.
#
function step_server_config

	title "/etc/gitofish/gitofish.yml"

	set --local tmp ( mktemp )

	printf '%s\n' \
		"# Written by the gitofish installer." \
		"" \
		"gitolite_dir: $gtf_path_gitolite" \
		"gitofish_dir: $gtf_path_gitofish" \
		"hosting_user: $gtf_hosting_user" \
		"file_owner:   $gtf_file_owner" \
		"git_dirs:     $gtf_path_git_dirs" \
		"" \
		"# The deploy branch of repos without GTF_BRANCH (Q66)." \
		"#" \
		"branch: \"$gtf_branch\"" \
		"" \
		"# The author of server commits (B2)." \
		"#" \
		"identity:" \
		"  name:  \"$gtf_identity_name\"" \
		"  email: \"$gtf_identity_email\"" \
		"" \
		"# Seconds an operation waits for a repo's lock before it gives up (spec §6.4)." \
		"#" \
		"lock_timeout: $gtf_lock_timeout" \
		"" \
		"# The notify command of the periodic check (spec §9.3), when configured." \
		"#" \
		$gtf_notify_yaml > $tmp

	put $tmp /etc/gitofish/gitofish.yml root:$gtf_group_gitofish 0640
	rm $tmp

end


# ---------------------------------------------------------------------------------------------
# The etc module (spec §7)
# ---------------------------------------------------------------------------------------------

set --global etc_state  /var/lib/gitofish-etc
set --global etc_git    $etc_state/etc.git
set --global etc_config /etc/gitofish/etc.yml


# Before anything changes on the server: what would stop the etc module half way.
#
function step_etc_checks

	title "Etc module: checks"

	# What a run that stopped created is this install's (spec §6.9).
	#
	getent passwd $gtf_etc_hosting_user > /dev/null; and not ours "user $gtf_etc_hosting_user"
	and die "user '$gtf_etc_hosting_user' exists already"

	for path in $etc_state $gtf_etc_hosting_home
		test -e $path; and not ours "dir $path"; and die "$path exists already (the install record has no etc module)"
	end

	test -e /etc/sudoers.d/gitofish-etc; and not our_file /etc/sudoers.d/gitofish-etc
	and die "/etc/sudoers.d/gitofish-etc exists already (the install record has no etc module)"

	# The gitfile of an adoption that stopped is gitofish's own.
	#
	test -f /etc/.git; and not string match --quiet --regex -- "^gitdir: "( string escape --style=regex $etc_git )"/?\$" ( cat /etc/.git )
	and die "/etc/.git is a file: /etc is in a git repo elsewhere already, adopt it by hand"


	# Private keys in the history to keep (Q73): the admin decides, the installer only says so.
	#
	if test -d /etc/.git; and command --query git; and not set --query gtf_etc_scrub_history[1]

		set --local keys ( git --git-dir=/etc/.git log --all --format= --name-only -- $etc_ignore_keys[2..] 2>/dev/null | sort --unique )

		if set --query keys[1]
			set_color --bold yellow
			echo "warning: the history of /etc/.git holds private keys, and will be in every clone of the etc repo:"
			printf '  %s\n' $keys
			echo "To remove them from every commit at adoption, add to the etc section of the configuration:"
			echo "  scrub_history:"
			printf '    - %s\n' $etc_ignore_keys[2..]
			set_color normal
		end
	end


	# etckeeper commits /etc with the git command line, outside gitofish's lock (spec §7.10): it goes,
	# with the admin's approval only. Its history is kept.
	#
	if command --query etckeeper; or test -e /etc/.etckeeper

		if test $gtf_etc_remove_etckeeper != true

			die "this server uses etckeeper. The etc module replaces it: the installer would remove" \
				"etckeeper, keeping its history in /etc/.git as the history of the etc repo." \
				"To approve, add 'remove_etckeeper: true' to the etc section of the configuration." \
				"Nothing was changed."
		end

		echo "etckeeper found: it will be removed (remove_etckeeper: true), its history kept."

	else if test -d /etc/.git

		echo "/etc/.git found: its history will be kept."

	end

end


function step_etc_users

	title "Etc module: user $gtf_etc_hosting_user"

	# As the content instance's hosting user: it runs gitolite, through sshd.
	#
	if not getent passwd $gtf_etc_hosting_user > /dev/null
		claim "user $gtf_etc_hosting_user"
		claim "dir $gtf_etc_hosting_home"
		useradd --system --create-home --home-dir $gtf_etc_hosting_home --shell /bin/sh \
			--groups $gtf_group_gitolite $gtf_etc_hosting_user                             ; or die "useradd $gtf_etc_hosting_user"
	end

	chmod 0700 $gtf_etc_hosting_home                                                      ; or die "chmod $gtf_etc_hosting_home"

	as_user $gtf_etc_hosting_user git config --global init.defaultBranch $gtf_etc_branch  ; or die "init.defaultBranch"

	# The git dir, lock, claims and package list: root's only (spec §7.3).
	#
	claim "dir $etc_state"
	install --directory --owner=root --group=root --mode=0700 $etc_state                 ; or die "mkdir $etc_state"

end


function step_etc_gitofish

	title "Etc module: gitolite code, sudoers, $etc_config"

	instance etc

	# Only root runs the remote wrapper of the etc instance.
	#
	local_code gitolite-etc remote-etc root


	set --local file  /etc/sudoers.d/gitofish-etc
	set --local hu    $gtf_etc_hosting_user

	test $new_etc = true; and test -e $file; and not our_file $file; and die "$file exists already"
	set --local gf    $gtf_path_gitofish
	set --local shell $gtf_path_gitolite/src/gitolite-shell

	set --local text \
		"# Generated by the gitofish installer, see spec §7.2." \
		"" \
		"# The etc instance's triggers and hook run gitofish as root, with the etc configuration only." \
		"# Arguments only, no environment." \
		"#" \
		"$hu ALL = (root) NOPASSWD: $gf/gitofish --config $etc_config *" \
		"" \
		"# root talks to the etc instance without SSH, under the gitolite name root: gitolite-shell" \
		"# needs these two variables, which sshd would provide (§91 X-1)." \
		"#" \
		"Defaults!$shell env_keep += \"SSH_ORIGINAL_COMMAND SSH_CONNECTION\""

	set --local tmp ( mktemp )
	printf '%s\n' $text > $tmp

	visudo --check --quiet --file=$tmp > /dev/null; or die "the generated sudoers file does not validate: $tmp"

	put $tmp $file root:root 0440
	rm $tmp


	set tmp ( mktemp )

	printf '%s\n' \
		"# Written by the gitofish installer: the etc instance (spec §7.2)." \
		"" \
		"gitolite_dir: $gtf_path_gitolite" \
		"gitofish_dir: $gtf_path_gitofish" \
		"remote:       $gf/remote-etc" \
		"hosting_user: $gtf_etc_hosting_user" \
		"file_owner:   root" \
		"git_dirs:     $etc_state" \
		"branch:       \"$gtf_etc_branch\"" \
		"" \
		"identity:" \
		"  name:  \"$gtf_etc_identity_name\"" \
		"  email: \"$gtf_etc_identity_email\"" \
		"" \
		"# Seconds an operation waits for a repo's lock before it gives up (spec §6.4)." \
		"#" \
		"lock_timeout: $gtf_lock_timeout" \
		"" \
		"# The notify command of the periodic check (spec §9.3), when configured." \
		"#" \
		$gtf_notify_yaml > $tmp

	put $tmp $etc_config root:root 0600
	rm $tmp

end


function step_etc_gitolite

	title "Etc module: gitolite instance of $gtf_etc_hosting_user"

	gitolite_instance $gtf_etc_hosting_user $gtf_etc_hosting_home gitolite-etc keydir-etc gitolite_conf_etc $gtf_etc_admin_name

	as_user $gtf_etc_hosting_user git -C $gtf_etc_hosting_home/repositories/etc.git symbolic-ref HEAD refs/heads/$gtf_etc_branch
	or die "setting HEAD of etc"

end


# The etc instance's initial gitolite.conf: the rules of spec §3.4, with root as the file owner.
#
function gitolite_conf_etc

	set --local admins @etc-admins
	set --local branch "refs/heads/$gtf_etc_branch\$"

	echo "# Initial configuration written by the gitofish installer. From now on, edit it in gitolite-admin."
	echo "#"
	echo "# Whoever can push to etc's deploy branch is root on this server (spec §7.1)."
	echo
	echo "$admins = $gtf_etc_admin_name"
	echo
	echo "repo gitolite-admin"
	echo "    RW+ = $admins"
	echo
	echo "repo etc"
	echo
	echo "    # Developers: fast-forward and merge on the deploy branch, never rewind or delete it (P4)."
	echo "    # root, the file owner: may rewind it, because the deployed files are the truth (P3)."
	echo "    #"
	echo "    RWCM    $branch = $admins"
	echo "    RW+C    $branch = root"
	echo "    -       $branch = @all"
	echo "    RW+CDM            = $admins"
	echo "    option  deny-rules = 1"
	echo
	echo "    # The deploy step fetches the pushed commit by hash before any ref points to it (P8)."
	echo "    #"
	echo "    config  uploadpack.allowAnySHA1InWant = true"
	echo
	echo "    option  ENV.GTF_TREE   = /etc"
	echo "    option  ENV.GTF_GITDIR = $etc_git"
	echo "    option  ENV.GTF_BRANCH = $gtf_etc_branch"

end


# What gitofish ignores in /etc: files that are generated or change on their own (etckeeper's list, in
# substance), when /etc has no .gitignore yet.
#
set --global etc_ignore_default \
	"# Written by the gitofish installer: files that are generated or change on their own." \
	"*.dpkg-*" \
	"*.ucf-*" \
	"*.old" \
	"*~" \
	".pwd.lock" \
	"adjtime" \
	"aliases.db" \
	"apparmor.d/cache/" \
	"blkid.tab" \
	"blkid.tab.old" \
	"ld.so.cache" \
	"lvm/archive/" \
	"lvm/backup/" \
	"lvm/cache/" \
	"mtab" \
	"udev/hwdb.bin"

# Always added (Q68): a copy of these lets anyone impersonate the server.
#
set --global etc_ignore_keys \
	"# gitofish: the server's private keys stay on the server (spec §7.6, Q68)." \
	"ssh/ssh_host_*_key" \
	"ssl/private/" \
	"letsencrypt/accounts/" \
	"letsencrypt/keys/" \
	"letsencrypt/archive/*/privkey*.pem"


# Remove etc.scrub_history from every commit of the history to adopt (§7.6, Q73), then the objects that
# held them. For filter-branch the repo is bare while it runs (it ignores `git -c`): it leaves /etc
# alone.
#
function scrub_history

	set --local git   git --git-dir=$etc_git
	set --local paths

	for path in $gtf_etc_scrub_history
		set --append paths "'$path'"
	end

	echo "Removing from every commit of the history: $gtf_etc_scrub_history"

	$git config core.bare true                                                  ; or die "git config core.bare"

	env FILTER_BRANCH_SQUELCH_WARNING=1 $git filter-branch --force --prune-empty --tag-name-filter cat -d $etc_git/filter-branch \
		--index-filter "git rm -r --cached --ignore-unmatch --quiet -- $paths" -- --all > /dev/null
	set --local result $status

	$git config core.bare false                                                 ; or die "git config core.bare"
	test $result -eq 0; or die "git filter-branch: scrubbing the history of $etc_git"

	for ref in ( $git for-each-ref --format='%(refname)' refs/original/ )
		$git update-ref -d $ref                                                  ; or die "deleting $ref"
	end

	$git reflog expire --expire=now --all                                       ; or die "git reflog expire"
	$git gc --prune=now --quiet                                                 ; or die "git gc"

	set --local left ( $git log --all --format= --name-only -- $gtf_etc_scrub_history | sort --unique )
	set --query left[1]; and die "still in the history after scrubbing: $left"

end


# apt's hooks for the etc repo (spec §7.8).
#
function etc_apt_hooks

	command --query apt-get; or return 0

	set --local args --repo etc --tree /etc --git-dir $etc_git --branch $gtf_etc_branch
	set --local cmd  "$gtf_path_gitofish/gitofish --config $etc_config apt"

	put_lines /etc/apt/apt.conf.d/05gitofish root:root 0644 \
		"// Written by the gitofish installer: record package installs in the etc repo (spec §7.8)." \
		"// A hook never stops apt." \
		"DPkg::Pre-Invoke  { \"$cmd pre  $args || true\"; };" \
		"DPkg::Post-Invoke { \"$cmd post $args || true\"; };"

end


# ---------------------------------------------------------------------------------------------
# The periodic check (spec §9)
# ---------------------------------------------------------------------------------------------

# The timer of one instance: installed and started with `watch:` in the configuration (opt in), removed
# without it, also when it was installed by an earlier run.
#
# usage: watch_timer <instance name> <hosting user> <LOCAL_CODE dir name>
#
function watch_timer --argument-names name hu code

	set --local unit /etc/systemd/system/gitofish-watch-$name

	if test $gtf_watch != true

		test -e $unit.timer; or return 0

		systemctl disable --now --quiet gitofish-watch-$name.timer
		rm --force $unit.timer $unit.service
		systemctl daemon-reload                                                      ; or die "systemctl daemon-reload"

		echo "$name: timer removed"
		return 0

	end

	put_lines $unit.service root:root 0644 \
		"# Written by the gitofish installer: the periodic check of the $name instance (spec §9)." \
		"" \
		"[Unit]" \
		"Description=gitofish: the periodic check of the $name instance" \
		"" \
		"[Service]" \
		"Type=oneshot" \
		"User=$hu" \
		"ExecStart=$gtf_path_gitofish/$code/watch"

	put_lines $unit.timer root:root 0644 \
		"# Written by the gitofish installer: the periodic check of the $name instance (spec §9)." \
		"" \
		"[Unit]" \
		"Description=gitofish: the periodic check of the $name instance, every $gtf_watch_interval" \
		"" \
		"[Timer]" \
		"OnActiveSec=5min" \
		"OnUnitInactiveSec=$gtf_watch_interval" \
		"RandomizedDelaySec=1min" \
		"" \
		"[Install]" \
		"WantedBy=timers.target"

	systemctl daemon-reload                                                          ; or die "systemctl daemon-reload"
	# Restarted, not only started: a changed interval applies now.
	#
	systemctl enable --quiet gitofish-watch-$name.timer                              ; or die "enabling gitofish-watch-$name.timer"
	systemctl restart gitofish-watch-$name.timer                                     ; or die "starting gitofish-watch-$name.timer"

	echo "$name: every $gtf_watch_interval"

end


function step_watch

	title "The periodic check"

	test $gtf_content = true; and watch_timer content $gtf_hosting_user     gitolite
	test $gtf_etc     = true; and watch_timer etc     $gtf_etc_hosting_user gitolite-etc

	test $gtf_watch = true; and test -z "$gtf_notify_yaml"; and echo "No notify command: server changes are reported in the journal only."

	return 0

end


function step_etc_adopt

	title "Etc module: adopting /etc"

	# The existing history first: out of the tree, before etckeeper goes. Purging etckeeper runs
	# `etckeeper uninit`, which deletes /etc/.git, when /etc/.etckeeper exists.
	#
	if test -d /etc/.git
		mv /etc/.git $etc_git                                                   ; or die "moving /etc/.git to $etc_git"
		chown --recursive root:root $etc_git                                    ; or die "chown $etc_git"
		chmod 0700 $etc_git                                                     ; or die "chmod $etc_git"
	end

	if command --query etckeeper; or test -e /etc/.etckeeper

		# .gitofish.yml replaces it.
		#
		rm --force /etc/.etckeeper

		# Packages are removed with the system's umask: their maintainer scripts expect it.
		#
		set --local before ( umask )
		umask 0022
		env DEBIAN_FRONTEND=noninteractive apt-get --quiet --assume-yes purge etckeeper > /dev/null
		set --local result $status
		umask $before

		test $result -eq 0; or die "apt-get purge etckeeper"

	end


	set --local ignore /etc/.gitignore

	if not test -e $ignore
		printf '%s\n' $etc_ignore_default > $ignore                              ; or die "writing $ignore"
	end

	# Each key line that is missing, under the block's heading: a reinstall adds those this installer
	# knows and an older one didn't.
	#
	set --local lines ( cat $ignore )

	if not contains -- "$etc_ignore_keys[1]" $lines
		printf '\n%s\n' "$etc_ignore_keys[1]" >> $ignore                         ; or die "writing $ignore"
	end

	for line in $etc_ignore_keys[2..]
		contains -- $line $lines; or echo $line >> $ignore                       ; or die "writing $ignore"
	end

	# What the admin had removed from the history stays out of it from now on.
	#
	for path in $gtf_etc_scrub_history
		contains -- $path ( cat $ignore ); or echo $path >> $ignore             ; or die "writing $ignore"
	end

	chmod 0644 $ignore

	test -d $etc_git; and set --query gtf_etc_scrub_history[1]; and scrub_history


	# The apt hooks (spec §7.8), before the adoption: they are part of /etc as adopted.
	#
	etc_apt_hooks


	$gtf_path_gitofish/gitofish --config $etc_config adopt --repo etc --tree /etc --git-dir $etc_git --branch $gtf_etc_branch
	or die "gitofish adopt: /etc is not adopted"

end


# ---------------------------------------------------------------------------------------------
# Running it again (spec §3.6)
# ---------------------------------------------------------------------------------------------

# Before anything changes: the files the installer wrote last time must be as it wrote them. An edit
# is never overwritten silently, nor merged: the admin moves it where it belongs. A missing file is
# written again.
#
function step_changed_by_hand

	title "Files changed by hand since the last install"

	set --local changed

	for i in ( seq ( count $gtf_record_file ) )

		set --local file $gtf_record_file[$i]

		test -e $file; or continue

		test ( sha256sum $file | string split --fields 1 ' ' ) = $gtf_record_hash[$i]
		or set --append changed $file

	end

	set --query changed[1]; or begin; echo "none"; return 0; end

	die "these files were changed since the last install:"\n( printf '  %s\n' $changed | string collect )\n \
		"The installer writes them again, and doesn't overwrite an edit. Move the change where it belongs" \
		"(gitolite.conf in gitolite-admin for gitolite, a file of your own in sudoers.d for sudo) and put" \
		"the file back, or remove it to have it written again. Nothing was changed."

end


# The holder of a repo lock (§2.4: "<pid> <start time>"), if its process still runs: prints the pid.
#
function lock_holder --argument-names file

	set --local holder ( string split ' ' -- ( cat $file 2>/dev/null ) )
	set --query holder[2]; or return 1

	set --local stat ( cat /proc/$holder[1]/stat 2>/dev/null ); or return 1

	# Field 22, the start time. The command name, field 2, may hold spaces: count from the last ')'.
	#
	set --local fields ( string split ' ' -- ( string replace --regex '^.*\) ' '' -- "$stat" ) )

	test "$fields[20]" = "$holder[2]"; or return 1

	echo $holder[1]

end


# Stop new operations (the pre-git trigger and the apt hooks check the maintenance file), then wait
# for those that run: at most 5 minutes. The maintenance file goes when the installer exits, also when
# it fails: a failed upgrade must not leave the server refusing every push.
#
function step_maintenance

	title "Stopping operations while upgrading"

	echo "Upgrading. Started "( date --iso-8601=seconds ) > $maintenance; or die "writing $maintenance"

	function remove_maintenance --on-event fish_exit
		rm --force $maintenance
	end

	set --local locks

	test $gtf_had_content = true; and set --append locks $gtf_path_git_dirs/*.lock
	test $gtf_had_etc     = true; and set --append locks $etc_state/etc.lock

	set --local deadline ( math ( date +%s ) + 300 )
	set --local told

	while true

		set --local busy

		for lock in $locks
			set --local pid ( lock_holder $lock ); and set --append busy ( path change-extension '' ( path basename $lock ) )" (process $pid)"
		end

		set --query busy[1]; or break

		if test "$told" != "$busy"
			echo "waiting for: $busy"
			set told $busy
		end

		test ( date +%s ) -lt $deadline
		or die "still running after 5 minutes: $busy. Nothing was changed: run the installer again later."

		sleep 1

	end

	echo "no operation runs"

end


# The record of this run (spec §3.6), at the end of a run that succeeded, and only then.
#
function step_record

	title "Install record $record"

	set --local binary placeholder

	test -n "$gtf_binary"; and set binary ( $gtf_path_gitofish/gitofish --version 2>/dev/null | string collect )

	set --local lines \
		"# Written by the gitofish installer (spec §3.6): what it installed. Its next run reads it: don't edit." \
		"" \
		"state: installed" \
		"installer: \"$gtf_installer_version\"" \
		"binary: \"$binary\"" \
		"gitolite: \"$gitolite_commit\"" \
		"" \
		"config: $gtf_record_config" \
		"" \
		"files:"

	# Sorted: the steps of a first install and of a run again write them in different orders.
	#
	for file in ( printf '%s\n' $written | sort )
		set --append lines "  \"$file\": \""( sha256sum $file | string split --fields 1 ' ' )"\""
	end

	# Not through `put`, which would record a run in progress again.
	#
	printf '%s\n' $lines > $record.gitofish-new
	and chmod 0600 $record.gitofish-new
	and mv --force --no-target-directory $record.gitofish-new $record
	or die "writing $record"

end


# Before the first change: /etc/gitofish, and the record of a run in progress in it (spec §6.9).
#
function step_begin

	if not test -e /etc/gitofish

		# Not `claim`: the record goes into it.
		#
		set --append --global rec_created "dir /etc/gitofish"

	else if test $gtf_installed != true

		ours "dir /etc/gitofish"; or die "/etc/gitofish exists already"

	end

	install --directory --owner=root --group=root --mode=0755 /etc/gitofish; or die "mkdir /etc/gitofish"

	save_record

end


# With the etc module, what the installer wrote into /etc is tracked: commit it under a message of its
# own, rather than leave it to the next operation as a SECURITY commit.
#
function step_etc_commit

	title "Etc module: committing the installer's changes to /etc"

	$gtf_path_gitofish/gitofish --config $etc_config commit --message "gitofish installer: $gtf_installer_version" \
		--repo etc --tree /etc --git-dir $etc_git --branch $gtf_etc_branch
	or begin
		set_color --bold yellow
		echo "warning: committing failed: the next operation on the etc repo records the changes as a SECURITY commit"
		set_color normal
	end

end


# ---------------------------------------------------------------------------------------------
# Main
# ---------------------------------------------------------------------------------------------

test ( id --user ) -eq 0; or die "must run as root"

# Checks, before anything changes on the server.
#
test $gtf_installed = true; and step_changed_by_hand
test $new_etc       = true; and step_etc_checks

if test "$gtf_dry_run" = true
	title "Dry run: the checks passed, nothing changed."
	exit 0
end

# Packages are installed with the system's umask: their maintainer scripts expect it.
#
step_prerequisites

# From here on, created files are private unless a step says otherwise.
#
umask 0077

test $gtf_installed = true; and step_maintenance

step_begin

step_groups
step_gitolite
step_gitofish

if test $new_content = true

	step_content_users
	step_content_gitofish
	step_sudoers
	step_content_gitolite
	step_server_config

else if test $gtf_content = true

	step_content_gitofish
	step_sudoers
	step_server_config
	gitolite_upgrade $gtf_hosting_user $gtf_hosting_home gitolite

end

if test $new_etc = true

	step_etc_users
	step_etc_gitofish
	step_etc_gitolite
	step_etc_adopt

else if test $gtf_etc = true

	step_etc_gitofish
	etc_apt_hooks
	gitolite_upgrade $gtf_etc_hosting_user $gtf_etc_hosting_home gitolite-etc

end

step_watch
step_record

test $gtf_etc = true; and step_etc_commit

title "Installed."

# Explicit: set_color in `title` fails without a terminal, and would be the script's status.
#
exit 0
