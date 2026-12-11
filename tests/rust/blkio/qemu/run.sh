# Lunar QEMU section. Makes /dev/lunar_blkio a loop device over a tmpfs file,
# then reloads lunar_blkio, which writes and reads an encrypted extent on it
# (see main.rs), and prints its BLKIO lines. The last line is
# "BLKIO-SECTION pass" or "BLKIO-SECTION fail". Compatible with BusyBox sh.
# The initramfs has no devtmpfs, so the section makes its own device nodes.
B=/bin/busybox
blkio_ko=$($B find /lib/modules -name lunar_blkio.ko | $B head -n 1)
blkio_result=fail
$B rmmod lunar_blkio 2>/dev/null
$B mkdir -p /tmp
$B mount -t tmpfs tmpfs /tmp
if [ -n "$blkio_ko" ] &&
    $B mknod /tmp/blkio_zero c 1 5 &&
    $B dd if=/tmp/blkio_zero of=/tmp/blkio.img bs=4096 count=64 2>/dev/null &&
    blkio_dev=$($B cat /sys/block/loop0/dev) &&
    $B mknod /dev/lunar_blkio b "${blkio_dev%:*}" "${blkio_dev#*:}" &&
    $B losetup /dev/lunar_blkio /tmp/blkio.img &&
    $B insmod "$blkio_ko"; then
    blkio_result=pass
fi
$B dmesg | $B grep -e 'lunar_blkio: BLKIO' -e 'lunar_blkio: blkio ok'
$B rmmod lunar_blkio 2>/dev/null
$B losetup -d /dev/lunar_blkio 2>/dev/null
echo "BLKIO-SECTION $blkio_result"
