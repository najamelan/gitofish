"""
Turn the installer's YAML configuration into fish variables (spec §3.2).

Why Python: fish cannot parse YAML, and the configuration is YAML (decision Q49). This is
the only non-fish part of the installer. It runs on the dev machine, validates everything
it can before anything is sent to the server, applies the defaults, and prints a fish file
of `set --global gtf_…` lines. Everything after that is fish.

Lists of repos and admins become parallel fish lists: `gtf_repo_name[i]` belongs with
`gtf_repo_tree[i]`, and so on.

Usage: python3 -I config.py <config.yml> [<installed.yml>]   (prints the fish file on stdout, errors
       on stderr)

With the install record of the server (spec §3.6), it also compares the configuration with what is
installed, and prints the plan of the run as `gtf_plan`: what changes, what is added, what is ignored.
A change that can't be made is an error.
"""

import fnmatch
import json
import os
import re
import sys

import yaml


# Groups that must never be used as a runtime group: membership in any of them is a path to
# root or to other users' data (spec §5.4). The root helper on the server checks the same list.
#
DENIED_GROUPS = [ "root", "sudo", "wheel", "adm", "admin", "shadow", "disk", "kmem", "tty",
                  "docker", "lxd", "libvirt", "kvm", "systemd-journal", "staff", "src", "operator" ]

NAME_RE = re.compile( r"^[a-z_][a-z0-9_-]{0,31}$"        )   # user and group names (shadow-utils)
REPO_RE = re.compile( r"^[A-Za-z0-9][A-Za-z0-9._-]{0,99}$" )   # no slashes: one level of repos only for now


class ConfigError( Exception ):
	pass


def fail( msg ):
	raise ConfigError( msg )


def get( d, key, default, kind, where ):
	"""Read an optional key and check its type."""

	if d is None or key not in d or d[key] is None:
		return default

	value = d[key]

	if not isinstance( value, kind ):
		fail( f"{where}.{key}: expected {kind.__name__}, got {type(value).__name__}" )

	return value


def name( value, where ):
	if not NAME_RE.match( value ):
		fail( f"{where}: '{value}' is not a valid user or group name" )
	return value


def abspath( value, where ):
	if not value.startswith( "/" ) or "/../" in value + "/" :
		fail( f"{where}: '{value}' must be an absolute path without '..'" )
	return value.rstrip( "/" ) or "/"


def fish_quote( value ):
	"""Quote a string for fish: single quotes, with \\ and ' escaped."""

	return "'" + str( value ).replace( "\\", "\\\\" ).replace( "'", "\\'" ) + "'"


def convert( path ):

	base = os.path.dirname( os.path.abspath( path ) )

	def local_file( value, where ):
		"""A file on the dev machine; relative paths are relative to the configuration file."""

		p = os.path.normpath( os.path.join( base, os.path.expanduser( value ) ) )

		if not os.path.isfile( p ):
			fail( f"{where}: file not found: {p}" )

		return p


	with open( path ) as f:
		cfg = yaml.safe_load( f ) or {}

	if not isinstance( cfg, dict ):
		fail( "the configuration must be a mapping" )

	known = { "server", "binary", "paths", "groups", "runtime_groups", "watch", "content", "etc" }
	unknown = set( cfg ) - known

	if unknown:
		fail( f"unknown top level keys: {', '.join( sorted( unknown ) )}" )

	out = {}


	# server: how to reach it. host_name empty means: ask the server for its hostname.
	#
	server = get( cfg, "server", {}, dict, "config" )
	out["ssh_host"  ] = get( server, "host"     , None, str, "server" ) or fail( "server.host is required" )
	out["ssh_config"] = local_file( server["ssh_config"], "server.ssh_config" ) if server.get( "ssh_config" ) else ""
	out["host_name" ] = get( server, "host_name", "", str, "server" )


	# binary: the gitofish server binary. Empty means: install the placeholder that refuses
	# every operation (fail closed, P6), until the Rust binary exists.
	#
	out["binary"] = local_file( cfg["binary"], "binary" ) if cfg.get( "binary" ) else ""


	# paths: defaults from spec §3.2 and §5.4.
	#
	paths = get( cfg, "paths", {}, dict, "config" )

	for key, default in [ ( "gitolite", "/usr/local/lib/gitolite" ),
	                      ( "gitofish", "/usr/local/lib/gitofish" ),
	                      ( "bin"     , "/usr/local/bin"          ),
	                      ( "git_dirs", "/var/lib/gitofish"       ),
	                      ( "trees"   , "/srv/gitofish"           ) ]:

		out[f"path_{key}"] = abspath( get( paths, key, default, str, "paths" ), f"paths.{key}" )


	groups = get( cfg, "groups", {}, dict, "config" )
	out["group_gitolite"] = name( get( groups, "gitolite", "gitolite", str, "groups" ), "groups.gitolite" )
	out["group_gitofish"] = name( get( groups, "gitofish", "gitofish", str, "groups" ), "groups.gitofish" )


	# runtime_groups: the allowlist of groups the file owner may join (spec §5.4, Q56).
	# Exact names or glob patterns.
	#
	allow = get( cfg, "runtime_groups", [ "www-data", "web-*" ], list, "config" )

	for g in allow:
		if not isinstance( g, str ) or not g:
			fail( "runtime_groups: entries must be non empty strings" )

	out["runtime_groups"] = allow


	# The periodic check (spec §9). Opt in: without `watch:`, no timer; without `notify:`, the journal only.
	#
	out.update( convert_watch( get( cfg, "watch", None, dict, "config" ) ) )


	# How long an operation waits for a repo's lock before it gives up (spec §6.4), in seconds.
	#
	lock_timeout = get( cfg, "lock_timeout", 600, int, "config" )

	if isinstance( lock_timeout, bool ) or lock_timeout < 1:
		fail( "lock_timeout: seconds, at least 1" )

	out["lock_timeout"] = str( lock_timeout )


	# The content module (the only module of phase 1). Absent means: not installed.
	#
	content = get( cfg, "content", None, dict, "config" )
	out["content"] = "true" if content is not None else "false"

	if content is not None:
		out.update( convert_content( content, out, allow, local_file ) )


	# The etc module (spec §7). Absent means: not installed.
	#
	etc = get( cfg, "etc", None, dict, "config" )
	out["etc"] = "true" if etc is not None else "false"

	if etc is not None:
		out.update( convert_etc( etc, out, local_file ) )

	if content is None and etc is None:
		fail( "the configuration has neither a content nor an etc module: nothing to install" )

	return out


def convert_watch( w ):

	r = { "watch": "false", "watch_interval": "", "notify_yaml": "" }

	if w is None:
		return r

	unknown = set( w ) - { "interval", "notify" }

	if unknown:
		fail( f"watch: unknown keys: {', '.join( sorted( unknown ) )}" )

	# A systemd time span: 15min, 1h, 1h30min.
	#
	interval = get( w, "interval", "15min", str, "watch" )

	if not re.match( r"^([0-9]+(us|ms|s|sec|m|min|h|hr|d|w)?)+$", interval ):
		fail( f"watch.interval: '{interval}' is not a time span like 15min or 1h" )

	r["watch"         ] = "true"
	r["watch_interval"] = interval

	notify = get( w, "notify", None, dict, "watch" )

	if notify is not None:

		unknown = set( notify ) - { "run", "timeout" }

		if unknown:
			fail( f"watch.notify: unknown keys: {', '.join( sorted( unknown ) )}" )

		run = get( notify, "run", None, list, "watch.notify" ) or fail( "watch.notify.run is required: the program and its arguments" )

		if not all( isinstance( a, str ) and a for a in run ):
			fail( "watch.notify.run: the program and its arguments, as non empty strings" )

		if not run[0].startswith( "/" ):
			fail( f"watch.notify.run: '{run[0]}': the program as an absolute path" )

		timeout = get( notify, "timeout", 30, int, "watch.notify" )

		if isinstance( timeout, bool ) or timeout < 1:
			fail( "watch.notify.timeout: seconds, at least 1" )

		# For the server configurations: one line of JSON, which is YAML.
		#
		r["notify_yaml"] = "notify: " + json.dumps( { "run": run, "timeout": timeout }, ensure_ascii=False )

	return r


def admins_of( section, where, reserved, local_file ):
	"""The admins of an instance: names and public key files."""

	admins = get( section, "admins", [], list, where )

	if not admins:
		fail( f"{where}.admins: at least one admin is required, or nobody can configure gitolite" )

	names, keys = [], []

	for i, a in enumerate( admins ):

		w = f"{where}.admins[{i}]"

		if not isinstance( a, dict ):
			fail( f"{w}: expected a mapping with name and key" )

		n = get( a, "name", None, str, w ) or fail( f"{w}.name is required" )

		# gitolite user names: letters, digits, and . _ - @, starting with a letter or digit.
		#
		if not re.match( r"^[A-Za-z0-9][A-Za-z0-9._@-]*$", n ):
			fail( f"{w}.name: '{n}' is not a valid gitolite user name" )

		if n == reserved or n in names:
			fail( f"{w}.name: '{n}' is used twice (the file owner's gitolite name is reserved)" )

		names.append( n )
		keys .append( local_file( get( a, "key", None, str, w ) or fail( f"{w}.key is required" ), f"{w}.key" ) )

	return names, keys


def convert_etc( e, out, local_file ):

	r = {}
	r["etc_hosting_user"] = name   ( get( e, "hosting_user", "gitetc"      , str, "etc" ), "etc.hosting_user" )
	r["etc_hosting_home"] = abspath( get( e, "hosting_home", "/home/gitetc", str, "etc" ), "etc.hosting_home" )

	# A separate instance (Q13): its hosting user is root-equivalent, it can't be one of the content
	# module's users.
	#
	if r["etc_hosting_user"] in ( out.get( "hosting_user" ), out.get( "file_owner" ), "root" ):
		fail( f"etc.hosting_user: '{r['etc_hosting_user']}' is taken (the etc instance needs a user of its own)" )

	if r["etc_hosting_home"] == out.get( "hosting_home" ):
		fail( "etc.hosting_home: the content instance uses it already" )

	r["etc_branch"] = branch_name( get( e, "branch", out.get( "branch", "deploy" ), str, "etc" ), "etc.branch" )

	# Adopting a server that uses etckeeper removes it (§7.6): only with the admin's approval.
	#
	r["etc_remove_etckeeper"] = "true" if get( e, "remove_etckeeper", False, bool, "etc" ) else "false"

	# Paths to remove from every commit of the adopted history (§7.6). They go to an index filter of
	# git filter-branch, quoted: no quotes, no '..', relative to /etc.
	#
	scrub = get( e, "scrub_history", [], list, "etc" )

	for path in scrub:
		if not isinstance( path, str ) or not re.match( r"^[A-Za-z0-9._*?+@-][A-Za-z0-9._*?+@/-]*$", path ) or ".." in path.split( "/" ):
			fail( f"etc.scrub_history: '{path}' must be a path relative to /etc, without '..'" )

	r["etc_scrub_history"] = scrub

	identity = get( e, "identity", {}, dict, "etc" )
	r["etc_identity_name" ] = get( identity, "name" , "root", str, "etc.identity" )
	r["etc_identity_email"] = get( identity, "email", ""    , str, "etc.identity" )

	r["etc_admin_name"], r["etc_admin_key"] = admins_of( e, "etc", "root", local_file )

	# gitofish adopt runs at install: the placeholder can't.
	#
	if not out["binary"]:
		fail( "etc: the etc module needs the gitofish binary (binary:), to adopt /etc at install" )

	return r


def branch_name( branch, where ):
	"""A branch name gitofish accepts: no option-like or path-escaping names."""

	if not re.match( r"^[A-Za-z0-9][A-Za-z0-9._/-]*$", branch ) or ".." in branch or branch.endswith( ( "/", ".lock" ) ):
		fail( f"{where}: '{branch}' is not a valid branch name" )

	return branch


def convert_content( c, out, allow, local_file ):

	r = {}
	r["hosting_user"] = name   ( get( c, "hosting_user", "gitcontent"      , str, "content" ), "content.hosting_user" )
	r["hosting_home"] = abspath( get( c, "hosting_home", "/home/gitcontent", str, "content" ), "content.hosting_home" )
	r["file_owner"  ] = name   ( get( c, "file_owner"  , "content"         , str, "content" ), "content.file_owner"   )

	# The instance's default deploy branch (Q66): the default of each repo's branch, git's
	# init.defaultBranch for the hosting user, and the binary's default.
	#
	r["branch"] = branch_name( get( c, "branch", "deploy", str, "content" ), "content.branch" )

	# The identity of server commits (B2). The email defaults to <file owner>@<host name>,
	# which needs the host name: left empty here, the server fills it in.
	#
	identity = get( c, "identity", {}, dict, "content" )
	r["identity_name" ] = get( identity, "name" , r["file_owner"], str, "content.identity" )
	r["identity_email"] = get( identity, "email", ""             , str, "content.identity" )


	# Admins: developers with full rights in gitolite-admin and the developer rights of
	# spec §3.4 on the managed repos. Their public key goes into gitolite's keydir.
	#
	r["admin_name"], r["admin_key"] = admins_of( c, "content", r["file_owner"], local_file )


	# Repos. `deploy: false` marks a repo that is only used as a submodule: it gets the
	# access rules, but no tree.
	#
	repos = get( c, "repos", [], list, "content" )

	fields = [ "name", "deploy", "tree", "git_dir", "branch", "runtime_group", "remove_dot_git" ]

	for f in fields:
		r[f"repo_{f}"] = []

	for i, repo in enumerate( repos ):

		where = f"content.repos[{i}]"

		if not isinstance( repo, dict ):
			fail( f"{where}: expected a mapping" )

		n = get( repo, "name", None, str, where ) or fail( f"{where}.name is required" )

		if not REPO_RE.match( n ) or n == "gitolite-admin":
			fail( f"{where}.name: '{n}' is not a valid repo name" )

		if n in r["repo_name"]:
			fail( f"{where}.name: '{n}' is used twice" )

		deploy = get( repo, "deploy", True, bool, where )
		branch = branch_name( get( repo, "branch", r["branch"], str, where ), f"{where}.branch" )

		tree = git_dir = group = ""
		remove = "false"

		if deploy:

			tree    = abspath( get( repo, "tree"   , f"{out['path_trees']}/{n}"        , str, where ), f"{where}.tree"    )
			git_dir = abspath( get( repo, "git_dir", f"{out['path_git_dirs']}/{n}.git" , str, where ), f"{where}.git_dir" )
			group   = name( get( repo, "runtime_group", None, str, where ) or fail( f"{where}.runtime_group is required" ), f"{where}.runtime_group" )
			remove  = "true" if get( repo, "remove_dot_git", False, bool, where ) else "false"

			if group in DENIED_GROUPS:
				fail( f"{where}.runtime_group: '{group}' grants root-equivalent rights, it is never allowed" )

			if not any( fnmatch.fnmatchcase( group, pattern ) for pattern in allow ):
				fail( f"{where}.runtime_group: '{group}' is not in runtime_groups {allow}" )

		r["repo_name"          ].append( n                                  )
		r["repo_deploy"        ].append( "true" if deploy else "false"      )
		r["repo_tree"          ].append( tree                               )
		r["repo_git_dir"       ].append( git_dir                            )
		r["repo_branch"        ].append( branch                             )
		r["repo_runtime_group" ].append( group                              )
		r["repo_remove_dot_git"].append( remove                             )

	return r


# What the record keeps of the configuration: everything but how to reach the server and the files
# on the dev machine.
#
NOT_RECORDED = { "ssh_host", "ssh_config", "binary", "admin_key", "etc_admin_key" }

# Kinds of keys (spec §3.6). Everything else is fixed: changing it means moving data.
#
CHANGEABLE = { "host_name", "runtime_groups", "identity_name", "identity_email", "etc_identity_name", "etc_identity_email",
               "watch", "watch_interval", "notify_yaml", "lock_timeout" }
ADMINS     = { "admin_name", "etc_admin_name" }   # and repo_*: gitolite-admin's after the install

# The configuration's names of the keys, for messages.
#
NAMES = {
	"host_name"           : "server.host_name"        ,
	"runtime_groups"      : "runtime_groups"          ,
	"watch"               : "watch"                   ,
	"watch_interval"      : "watch.interval"          ,
	"notify_yaml"         : "watch.notify"            ,
	"lock_timeout"        : "lock_timeout"            ,
	"hosting_user"        : "content.hosting_user"    ,
	"hosting_home"        : "content.hosting_home"    ,
	"file_owner"          : "content.file_owner"      ,
	"branch"              : "content.branch"          ,
	"identity_name"       : "content.identity.name"   ,
	"identity_email"      : "content.identity.email"  ,
	"admin_name"          : "content.admins"          ,
	"etc_hosting_user"    : "etc.hosting_user"        ,
	"etc_hosting_home"    : "etc.hosting_home"        ,
	"etc_branch"          : "etc.branch"              ,
	"etc_remove_etckeeper": "etc.remove_etckeeper"    ,
	"etc_scrub_history"   : "etc.scrub_history"       ,
	"etc_identity_name"   : "etc.identity.name"       ,
	"etc_identity_email"  : "etc.identity.email"      ,
	"etc_admin_name"      : "etc.admins"              ,
}


def name_of( key ):

	if key.startswith( "repo_" ):
		return "content.repos"

	if key.startswith( ( "path_", "group_" ) ):
		return key.replace( "path_", "paths.", 1 ).replace( "group_", "groups.", 1 )

	return NAMES.get( key, key )


def module_of( key ):
	"""content, etc, or None for keys both modules share."""

	if key in ( "content", "etc" ) or key.startswith( ( "path_", "group_" ) ) or key in ( "runtime_groups", "host_name", "watch", "watch_interval", "notify_yaml", "lock_timeout" ):
		return None

	return "etc" if key.startswith( "etc_" ) else "content"


def shown( value ):

	text = ", ".join( value ) if isinstance( value, list ) else str( value )

	return f"'{text}'" if text else "(default)"


def plan( out, record ):
	"""
	Compare the configuration with the install record (spec §3.6). Returns the plan's variables, and
	the configuration to record after this run: gitolite-admin's keys keep their installed values.
	"""

	if not isinstance( record, dict ) or not isinstance( record.get( "config" ), dict ):
		fail( "the install record on the server can't be read: /etc/gitofish/installed.yml has no 'config'" )

	# A run that stopped (spec §6.9): its record says what was installed before it (`base`), which modules
	# it was adding, and what it created. This run finishes it: the same steps again.
	#
	resume = record.get( "state", "installed" ) == "installing"
	base   = record.get( "base", "true" ) in ( True, "true" ) if resume else True
	adding = [ m for m in ( record.get( "adding" ) or [] ) if m in ( "content", "etc" ) ] if resume else []

	old    = record["config"]
	new    = { k: v for k, v in out.items() if k not in NOT_RECORDED }
	kept   = dict( new )
	had    = { m: old.get( m ) == "true" and m not in adding for m in ( "content", "etc" ) }
	now    = { m: new.get( m ) == "true" for m in ( "content", "etc" ) }
	errors = []
	lines  = []
	admins = []

	if resume:
		lines.append( "finish the run that stopped" + ( f" (it was adding: {', '.join( adding )})" if adding else "" ) )

	for m in ( "content", "etc" ):

		if had[m] and not now[m]:
			errors.append( f"{m}: the {m} module is installed, the configuration has none: uninstalling is out of scope" )

		if m in adding and not now[m]:
			errors.append( f"{m}: the run that stopped was adding the {m} module: run with it, to finish it" )

		if now[m] and not had[m]:
			lines.append( f"add the {m} module" )


	# Without binary:, the placeholder would replace the binary the server runs: every push refused.
	#
	if base and not out["binary"] and record.get( "binary", "placeholder" ) not in ( "placeholder", "" ):
		errors.append( f"binary: the server runs {record['binary']}, the configuration names no binary: the placeholder would replace it" )


	for key in sorted( set( old ) | set( new ) ):

		m = module_of( key )

		# A module being added by the run that stopped: its keys made what it created, they can't change.
		#
		if key in ( "content", "etc" ) or ( m and not ( ( had[m] or m in adding ) and now[m] ) ):
			continue

		if old.get( key ) == new.get( key ):
			continue

		# Until the module is installed, its admins and repos are the configuration's, not gitolite-admin's.
		#
		if m in adding and ( key in ADMINS or key.startswith( "repo_" ) ):
			continue

		if key in CHANGEABLE:
			lines.append( f"change {name_of( key )}: {shown( old.get( key, '' ) )} → {shown( new.get( key, '' ) )}" )

		elif key in ADMINS or key.startswith( "repo_" ):

			if key in old:
				kept[key] = old[key]
			else:
				kept.pop( key, None )

			if name_of( key ) not in admins:
				admins.append( name_of( key ) )

		else:
			errors.append( f"{name_of( key )}: installed as {shown( old.get( key, '' ) )}, the configuration says {shown( new.get( key, '' ) )}" )


	if errors:
		fail( "the configuration can't be applied to the installed server (spec §3.6):\n  "
		    + "\n  ".join( errors )
		    + "\nThese can't change: it would mean moving data. Put back the installed values. Nothing was changed." )


	for name in admins:
		lines.append( f"ignore {name}: after the install, repos and admins are managed in gitolite-admin" )

	files = record.get( "files" ) or {}

	if not isinstance( files, dict ):
		fail( "the install record on the server can't be read: 'files' is not a mapping" )

	created = record.get( "created" ) or [] if resume else []

	if not isinstance( created, list ):
		fail( "the install record on the server can't be read: 'created' is not a list" )

	return {
		"installed"       : "true" if base else "false"                ,
		"resume"          : "true" if resume else "false"              ,
		"record_created"  : [ str( c ) for c in created ]              ,
		"had_content"     : "true" if had["content"] else "false"      ,
		"had_etc"         : "true" if had["etc"    ] else "false"      ,
		"plan"            : lines                                      ,
		"record_installer": str( record.get( "installer", "unknown" ) ),
		"record_binary"   : str( record.get( "binary"   , "unknown" ) ),
		"record_file"     : [ str( f ) for f in files          ]        ,
		"record_hash"     : [ str( h ) for h in files.values() ]        ,
	}, kept


def main():

	if len( sys.argv ) not in ( 2, 3 ):
		print( "usage: config.py <config.yml> [<installed.yml>]", file=sys.stderr )
		return 2

	try:
		out = convert( sys.argv[1] )

		if len( sys.argv ) == 3:

			with open( sys.argv[2] ) as f:
				extra, kept = plan( out, yaml.safe_load( f ) )

		else:
			extra, kept = { "installed": "false", "had_content": "false", "had_etc": "false", "record_created": [], "resume": "false" }, { k: v for k, v in out.items() if k not in NOT_RECORDED }

		out.update( extra )

		# The configuration for the record, as one line of JSON (which is YAML).
		#
		out["record_config"] = json.dumps( kept, ensure_ascii=False, sort_keys=True )

	except ( ConfigError, yaml.YAMLError, OSError ) as e:
		print( f"configuration error: {e}", file=sys.stderr )
		return 1

	print( "# Generated by installer/lib/config.py from", sys.argv[1], "- do not edit." )

	for key, value in out.items():

		values = value if isinstance( value, list ) else [ value ]

		print( f"set --global gtf_{key}", *map( fish_quote, values ) )

	return 0


if __name__ == "__main__":
	sys.exit( main() )
