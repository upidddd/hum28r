#!/bin/sh
# service.sh - put hum28r on a terminal with whatever init this system runs.
#
#     ./service.sh install tty2
#     ./service.sh remove tty2
#
# Knows runit (Devuan, Void, Artix), OpenRC (Gentoo, Alpine, Artix),
# sysvinit (Devuan, Gentoo), dinit (Artix, Chimera). For s6 it prints
# what to do, since every s6 setup is laid out differently.

set -e

action=$1
tty=${2:-tty2}
bin=${BINDIR:-/usr/local/bin}
cmd="$bin/hum28r-tty $tty $bin/hum28r $bin/hum28r-login $bin/hum28r-session"
name=hum28r-$tty

die() { echo "service.sh: $*" >&2; exit 1; }

[ "$action" = install ] || [ "$action" = remove ] ||
	die "usage: service.sh install|remove [tty]"
[ "$(id -u)" = 0 ] || die "run me as root"
case $tty in
''|*[!a-zA-Z0-9]*) die "bad terminal name: $tty" ;;
esac
[ -c "/dev/$tty" ] || die "no such terminal: /dev/$tty"
[ "$action" = remove ] || [ -x "$bin/hum28r-tty" ] ||
	die "$bin/hum28r-tty not found: run make install first"

# Which init is pid 1?
init=$(cat /proc/1/comm)
case $init in
runit|runit-init) init=runit ;;
s6-svscan|s6-linux-init) init=s6 ;;
dinit) init=dinit ;;
openrc-init) init=openrc ;;
init)
	if command -v openrc >/dev/null && [ -d /run/openrc ]; then
		init=openrc
	else
		init=sysvinit
	fi ;;
esac
echo "init: $init"

# Lines of /etc/inittab that are about this terminal.
on_tty="[[:space:]]$tty\([[:space:]]\|\$\)"

# Comment out a getty that /etc/inittab runs on this terminal.
inittab_off() {
	[ -f /etc/inittab ] || return 0
	[ -f /etc/inittab.hum28r.bak ] || cp /etc/inittab /etc/inittab.hum28r.bak
	sed -i "/^[^#].*getty.*$on_tty/s/^/#hum28r /" /etc/inittab
}

# And back.
inittab_on() {
	[ -f /etc/inittab ] || return 0
	sed -i "/^#hum28r .*$on_tty/s/^#hum28r //" /etc/inittab
}

# Make init read /etc/inittab again (busybox init has no telinit).
inittab_reload() {
	telinit q 2>/dev/null || kill -HUP 1
}

runit_dirs() {
	# Where service definitions live, and where enabled ones are linked.
	if [ -d /run/runit/service ]; then      # Artix
		sv=/etc/runit/sv; on=/run/runit/service
	elif [ -d /var/service ]; then          # Void
		sv=/etc/sv; on=/var/service
	else                                    # Devuan and others
		sv=/etc/sv; on=/etc/service
	fi
}

case $init/$action in
runit/install)
	runit_dirs
	mkdir -p "$sv/$name"
	printf '#!/bin/sh\nexec %s\n' "$cmd" >"$sv/$name/run"
	chmod 755 "$sv/$name/run"
	for g in agetty-$tty getty-$tty; do
		if [ -e "$on/$g" ]; then
			rm "$on/$g"
			echo "disabled $g"
		fi
	done
	ln -sfn "$sv/$name" "$on/$name"
	sv restart "$on/$name" >/dev/null 2>&1 || true  # if it ran already
	echo "added $sv/$name, enabled in $on"
	;;
runit/remove)
	runit_dirs
	rm -f "$on/$name"
	sleep 6                 # runsvdir notices within 5 seconds
	rm -rf "$sv/$name"
	echo "if a getty ran on $tty before, link it back into $on"
	;;

openrc/install)
	cat >"/etc/init.d/$name" <<EOF
#!/sbin/openrc-run
description="hum28r login on $tty"
supervisor=supervise-daemon
respawn_max=0
command=$bin/hum28r-tty
command_args="$tty $bin/hum28r $bin/hum28r-login $bin/hum28r-session"
EOF
	chmod 755 "/etc/init.d/$name"
	if [ -e "/etc/init.d/agetty.$tty" ]; then      # Artix, Alpine
		rc-service "agetty.$tty" stop || true
		rc-update del "agetty.$tty" default || true
	fi
	if [ "$(cat /proc/1/comm)" = init ]; then        # gettys in inittab
		inittab_off
		inittab_reload
	fi
	rc-update add "$name" default
	rc-service "$name" start
	;;
openrc/remove)
	rc-service "$name" stop || true
	rc-update del "$name" default || true
	rm -f "/etc/init.d/$name"
	if [ "$(cat /proc/1/comm)" = init ]; then
		inittab_on
		inittab_reload
	fi
	;;

sysvinit/install)
	inittab_off
	id=h${tty#tty}
	case $id in ?????*) id=${id#"${id%????}"} ;; esac       # at most 4 characters
	grep -q "hum28r-tty $tty " /etc/inittab ||
		echo "$id:2345:respawn:$cmd" >>/etc/inittab
	inittab_reload
	echo "edited /etc/inittab (backup: /etc/inittab.hum28r.bak)"
	;;
sysvinit/remove)
	sed -i "/hum28r-tty $tty /d" /etc/inittab
	inittab_on
	inittab_reload
	;;

dinit/install)
	if [ -e "/etc/dinit.d/agetty-$tty" ]; then
		dinitctl disable "agetty-$tty" || true
		dinitctl stop "agetty-$tty" || true
	fi
	printf 'type = process\ncommand = %s\nrestart = true\n' "$cmd" >"/etc/dinit.d/$name"
	dinitctl enable "$name"
	;;
dinit/remove)
	dinitctl disable "$name" || true
	dinitctl stop "$name" || true
	rm -f "/etc/dinit.d/$name"
	;;

s6/*)
	echo "make a longrun service with this run script and add it to your bundle:"
	printf '\n#!/bin/execlineb -P\n%s\n\n' "$cmd"
	;;
*)
	die "unknown init: $init (hum28r knows runit, openrc, sysvinit, dinit and s6, not systemd)"
	;;
esac
