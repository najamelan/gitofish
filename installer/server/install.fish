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
# Re-running the installer on a server where it already ran is not supported (spec §3, Q21):
# every step refuses to overwrite what it would create, rather than guess what to keep.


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


# Fill in the @PLACEHOLDERS@ of a file from installer/files and install it.
#
# usage: install_template <source> <destination> <owner:group> <mode>
#
function install_template --argument-names source destination owner mode

	set --local text ( string collect < $source )

	set text ( string replace --all @GITOFISH_DIR@ $gtf_path_gitofish  $text )
	set text ( string replace --all @GITOLITE_DIR@ $gtf_path_gitolite  $text )
	set text ( string replace --all @HOSTING_USER@ $gtf_hosting_user   $text )
	set text ( string replace --all @FILE_OWNER@   $gtf_file_owner     $text )

	string match --quiet --regex '@[A-Z_]+@' -- $text; and die "$source: unknown placeholder left"

	set --local tmp ( mktemp )
	printf '%s\n' $text > $tmp
	install --owner=( string split : $owner )[1] --group=( string split : $owner )[2] --mode=$mode $tmp $destination
	or die "installing $destination"
	rm $tmp

end


# Create a system group, refusing if it exists: it would mean that the installer ran before, or that
# the name is taken by something else, whose members we would then trust.
#
function new_group --argument-names group
	getent group $group > /dev/null; and die "group '$group' exists already (re-running the installer is not supported)"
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

end


function step_groups

	title "Groups: $gtf_group_gitolite, $gtf_group_gitofish"

	new_group $gtf_group_gitolite
	new_group $gtf_group_gitofish

	# Runtime groups belong to the web stack (php-fpm pools etc.), not to gitofish: they must exist.
	#
	for group in ( string match --invert '' -- $gtf_repo_runtime_group | sort --unique )
		getent group $group > /dev/null; or die "runtime group '$group' does not exist: create it first (it belongs to the web stack)"
	end

end


function step_gitolite

	title "Gitolite $gitolite_tag into $gtf_path_gitolite"

	test -e $gtf_path_gitolite; and die "$gtf_path_gitolite exists already"

	git clone --quiet --no-checkout $gitolite_url $gtf_path_gitolite                  ; or die "cloning gitolite"

	set --local commit ( git -C $gtf_path_gitolite rev-parse "$gitolite_tag^{commit}" )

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

	test -e $gtf_path_gitofish; and die "$gtf_path_gitofish exists already"

	set --local gf $gtf_path_gitofish
	set --local g  $gtf_group_gitofish
	set --local gl $gtf_group_gitolite

	# 0751: the hosting users are not in the gitofish group, but must reach gitolite/ below.
	#
	install --directory --owner=root --group=$g --mode=0751 $gf                       ; or die "mkdir $gf"

	if test -n "$gtf_binary"

		install --owner=root --group=$g --mode=0750 $stage/binary $gf/gitofish        ; or die "installing the binary"

	else

		echo "No binary configured: installing the placeholder, which refuses every operation."
		install_template $stage/files/gitofish-placeholder $gf/gitofish root:$g 0750

	end

	install_template $stage/files/remote $gf/remote root:$g 0750

	# Only root runs it (through sudo), nobody else needs to read it.
	#
	install_template $stage/files/join-runtime-group $gf/join-runtime-group root:root 0700


	# gitolite's LOCAL_CODE: the hosting users run these.
	#
	install --directory --owner=root --group=$gl --mode=0750 $gf/gitolite $gf/gitolite/hooks $gf/gitolite/hooks/common $gf/gitolite/triggers
	or die "mkdir $gf/gitolite"

	install_template $stage/files/gitolite/hooks/common/reference-transaction $gf/gitolite/hooks/common/reference-transaction root:$gl 0750
	install_template $stage/files/gitolite/triggers/gitofish-pre-git          $gf/gitolite/triggers/gitofish-pre-git          root:$gl 0750
	install_template $stage/files/gitolite/triggers/gitofish-post-compile     $gf/gitolite/triggers/gitofish-post-compile     root:$gl 0750
	install_template $stage/files/gitolite/triggers/gitofish-post-git         $gf/gitolite/triggers/gitofish-post-git         root:$gl 0750


	# /etc/gitofish: the runtime group allowlist for join-runtime-group. (Permissions come from each
	# repo's .gitofish.yml, applied without root: spec Q64.)
	#
	test -e /etc/gitofish; and die "/etc/gitofish exists already"

	install --directory --owner=root --group=root --mode=0755 /etc/gitofish
	or die "mkdir /etc/gitofish"

	printf '%s\n' "# Groups the file owner may join (exact names or globs), see join-runtime-group." $gtf_runtime_groups \
		> /etc/gitofish/runtime-groups

	chmod 0644 /etc/gitofish/runtime-groups

end


function step_sudoers

	title "sudoers"

	set --local file /etc/sudoers.d/gitofish

	test -e $file; and die "$file exists already"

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

	install --owner=root --group=root --mode=0440 $tmp $file; or die "installing $file"
	rm $tmp

end


function step_content_users

	title "Content module: users $gtf_hosting_user and $gtf_file_owner"

	getent passwd $gtf_hosting_user > /dev/null; and die "user '$gtf_hosting_user' exists already"
	getent passwd $gtf_file_owner   > /dev/null; and die "user '$gtf_file_owner' exists already"

	# The hosting user runs gitolite. It needs a real shell: sshd runs gitolite-shell through it.
	#
	useradd --system --create-home --home-dir $gtf_hosting_home --shell /bin/sh \
		--groups $gtf_group_gitolite $gtf_hosting_user                                  ; or die "useradd $gtf_hosting_user"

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

	useradd --system --no-create-home --home-dir /nonexistent --shell $nologin \
		--groups ( string join , $groups ) $gtf_file_owner                               ; or die "useradd $gtf_file_owner"


	# The parents of the git dirs and the trees (spec §5.4):
	#
	# - git dirs: only the file owner. This, not the umask, is what keeps the history away from the
	#   runtime users (§91 X-7).
	# - trees: others may traverse to their own tree, but not list which trees exist.
	#
	for dir in $gtf_path_git_dirs $gtf_path_trees
		test -e $dir; and die "$dir exists already"
	end

	install --directory --owner=$gtf_file_owner --group=$gtf_file_owner --mode=0700 $gtf_path_git_dirs ; or die "mkdir $gtf_path_git_dirs"
	install --directory --owner=$gtf_file_owner --group=$gtf_file_owner --mode=0711 $gtf_path_trees    ; or die "mkdir $gtf_path_trees"

end


function step_content_gitolite

	title "Content module: gitolite instance of $gtf_hosting_user"

	set --local home $gtf_hosting_home
	set --local hu   $gtf_hosting_user
	set --local rc   $home/.gitolite.rc

	# gitolite logs every command, also print-default-rc below, and gives up without its logs dir.
	#
	install --directory --owner=$hu --group=$hu --mode=0700 $home/.gitolite $home/.gitolite/logs $home/.gitolite/conf $home/.gitolite/keydir
	or die "mkdir $home/.gitolite"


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
		"    LOCAL_CODE => '$gtf_path_gitofish/gitolite'," \
		"    PRE_GIT    => [ 'gitofish-pre-git'  ]," \
		"    POST_GIT   => [ 'gitofish-post-git' ]," \
		"    POST_COMPILE => [ 'gitofish-post-compile' ],"

	set --local tmp ( mktemp )
	printf '%s\n' $text > $tmp
	install --owner=$hu --group=$hu --mode=0600 $tmp $rc; or die "writing $rc"
	rm $tmp


	# The initial gitolite.conf and the admins' keys. gitolite setup keeps an existing conf and
	# commits it, with the keydir, into the gitolite-admin repo. After that, gitolite-admin is the
	# configuration (spec §3.4, Q52).
	#
	for admin in $gtf_admin_name
		install --owner=$hu --group=$hu --mode=0600 $stage/keydir/$admin.pub $home/.gitolite/keydir/$admin.pub
		or die "installing the key of $admin"
	end

	set tmp ( mktemp )
	gitolite_conf > $tmp
	install --owner=$hu --group=$hu --mode=0600 $tmp $home/.gitolite/conf/gitolite.conf; or die "writing gitolite.conf"
	rm $tmp

	as_user $hu $gtf_path_gitolite/src/gitolite setup > /dev/null; or die "gitolite setup"

	# gitolite setup commits keydir only with `-pk`, which takes a single key. Without the keys in
	# gitolite-admin, the admins' first push to it would remove their keys from authorized_keys and
	# lock them out. So commit keydir the way setup does: ~/.gitolite is the work tree.
	#
	set --local git_admin env GIT_WORK_TREE=$home/.gitolite git -C $home/repositories/gitolite-admin.git

	as_user $hu $git_admin add keydir                                                  ; or die "git add keydir"
	as_user $hu $git_admin commit --quiet --message "gitofish install: admin keys" > /dev/null
	or die "committing keydir to gitolite-admin"


	# The rc must really be in effect.
	#
	test ( as_user $hu $gtf_path_gitolite/src/gitolite query-rc LOCAL_CODE ) = $gtf_path_gitofish/gitolite
	or die "gitolite does not use LOCAL_CODE $gtf_path_gitofish/gitolite"


	# HEAD of the bare repos: gitolite creates them pointing at master. Clones of a repo that only
	# has a deploy branch would check out nothing (§91 X-5).
	#
	for i in ( seq ( count $gtf_repo_name ) )

		as_user $hu git -C $home/repositories/$gtf_repo_name[$i].git symbolic-ref HEAD refs/heads/$gtf_repo_branch[$i]
		or die "setting HEAD of $gtf_repo_name[$i]"

	end

end


# The initial gitolite.conf (spec §3.4). The admin changes it later through gitolite-admin; gitofish
# then only warns about broken rules (Q52).
#
function gitolite_conf

	set --local admins @gitofish-admins

	echo "# Initial configuration written by the gitofish installer. From now on, edit it in gitolite-admin."
	echo "#"
	echo "# For every repo gitofish deploys (and every repo used as one of its submodules), the rules of"
	echo "# spec §3.4 must stay as they are: gitofish warns on a push to gitolite-admin that breaks them."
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
			echo "    option  ENV.GTF_TREE          = $gtf_repo_tree[$i]"
			echo "    option  ENV.GTF_GITDIR        = $gtf_repo_git_dir[$i]"
			echo "    option  ENV.GTF_BRANCH        = $gtf_repo_branch[$i]"
			echo "    option  ENV.GTF_RUNTIME_GROUP = $gtf_repo_runtime_group[$i]"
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
		"  email: \"$gtf_identity_email\"" > $tmp

	install --owner=root --group=$gtf_group_gitofish --mode=0640 $tmp /etc/gitofish/gitofish.yml; or die "writing gitofish.yml"
	rm $tmp

end


# ---------------------------------------------------------------------------------------------
# Main
# ---------------------------------------------------------------------------------------------

test ( id --user ) -eq 0; or die "must run as root"

# Phase 1 only has the content module (Q51); the files below are filled in from its users.
#
test $gtf_content = true; or die "the configuration has no content module: phase 1 installs nothing without it"

# Packages are installed with the system's umask: their maintainer scripts expect it.
#
step_prerequisites

# From here on, created files are private unless a step says otherwise.
#
umask 0077

step_groups
step_gitolite
step_gitofish

step_content_users
step_sudoers
step_content_gitolite
step_server_config

title "Installed."

# Explicit: set_color in `title` fails without a terminal, and would be the script's status.
#
exit 0
