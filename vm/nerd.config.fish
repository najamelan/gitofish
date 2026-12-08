alias disks="lsblk --output MODEL,NAME,SIZE,FSTYPE,MOUNTPOINT,UUID"

alias ba="buildah"
alias bac="buildah containers"
alias bai="buildah images"
alias bap="buildah push"
alias bad="buildah bud"

alias pm="podman"
alias pmr="podman run"
alias pmps="podman ps -a"
alias pmc="podman container"
alias pmi="podman images"
alias pmq="podman attach"

alias scs="systemctl status"
alias scc="systemctl cat"
alias scdr="systemctl daemon-reload"
alias sstart="systemctl start"
alias sstop="systemctl stop"
alias sreload="systemctl reload"
alias srestart="systemctl restart"
alias sc="systemctl"

alias jc="journalctl"
alias jcf="journalctl -f"

alias lns="ln -s -T"


function man --description "Wrap the 'man' manual page opener to use color in formatting"

	# based on this group of settings and explanation for them:
	# http://boredzo.org/blog/archives/2016-08-15/colorized-man-pages-understood-and-customized
	# converted to Fish shell syntax thanks to this page:
	# http://askubuntu.com/questions/522599/how-to-get-color-man-pages-under-fish-shell/650192

	# start of bold:
	set -x LESS_TERMCAP_md (set_color blue --italics)
	# end of all formatting:
	set -x LESS_TERMCAP_me (set_color normal)

	# start of standout (inverted colors):
	set -x LESS_TERMCAP_so (set_color --reverse)
	# end of standout (inverted colors):
	set -x LESS_TERMCAP_se (set_color normal)
	# (no change – I like the default)

	# start of underline:
	set -x LESS_TERMCAP_us (set_color --underline)
	# end of underline:
	set -x LESS_TERMCAP_ue (set_color normal)
	# (no change – I like the default)

	command man $argv

end
