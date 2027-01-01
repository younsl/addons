#!/bin/sh
# XFS is the default of Amazon Linux 2 and 2023, where resize2fs fails.
set -eu

# Hardened AMIs may run SSM commands as a non-root user.
SUDO=""
if [ "$(id -u)" -ne 0 ]; then
	if command -v sudo >/dev/null 2>&1; then
		SUDO="sudo"
	else
		echo "not running as root and sudo is unavailable; cannot resize" >&2
		exit 1
	fi
fi

part=$(findmnt -no SOURCE / || true)
if [ -z "$part" ]; then
	echo "could not resolve root device" >&2
	exit 1
fi

disk="/dev/$(lsblk -no PKNAME "$part" | head -n1)"
partnum=$(echo "$part" | grep -oE '[0-9]+$' || true)
if [ -z "$partnum" ]; then
	echo "could not derive partition number from $part" >&2
	exit 1
fi

fstype=$(findmnt -no FSTYPE /)
echo "root part=$part disk=$disk partnum=$partnum fstype=$fstype"

# growpart is non-zero when the partition is already at max size; tolerate that.
$SUDO growpart "$disk" "$partnum" || echo "growpart reported no change"

# resize2fs takes the partition device; xfs_growfs takes the mountpoint.
case "$fstype" in
ext2 | ext3 | ext4)
	$SUDO resize2fs "$part"
	;;
xfs)
	$SUDO xfs_growfs /
	;;
*)
	echo "unsupported root filesystem type: $fstype" >&2
	exit 1
	;;
esac

echo "after:"
df -h /
