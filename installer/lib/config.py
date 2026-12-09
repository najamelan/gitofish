"""
Turn the installer's YAML configuration into fish variables (spec §3.2).

Why Python: fish cannot parse YAML, and the configuration is YAML (decision Q49). This is
the only non-fish part of the installer. It runs on the dev machine, validates everything
it can before anything is sent to the server, applies the defaults, and prints a fish file
of `set --global gtf_…` lines. Everything after that is fish.

Lists of repos and admins become parallel fish lists: `gtf_repo_name[i]` belongs with
`gtf_repo_tree[i]`, and so on.

Usage: python3 -I config.py <config.yml>   (prints the fish file on stdout, errors on stderr)
"""

import fnmatch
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

	known = { "server", "binary", "paths", "groups", "runtime_groups", "content", "etc" }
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


def main():

	if len( sys.argv ) != 2:
		print( "usage: config.py <config.yml>", file=sys.stderr )
		return 2

	try:
		out = convert( sys.argv[1] )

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
