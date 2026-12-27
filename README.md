# recinit

recinit builds the initramfs: the small first system that a Linux kernel starts, which finds the real root filesystem and hands over to it. It needs no root rights, so an image can be built by an ordinary user, and what goes into the image comes from the files and folders you name.

It builds two kinds:

- **Live** (`build-tiny`): finds the live medium by its label and starts the system on it.
- **Installed** (`build-install`): starts an installed system. It checks the root filesystem, asks for the passphrase of an encrypted root, and sets up the two root partitions of an A/B installation.

LevitateOS, EmberOS and AcornOS start with these images. The installed image works with systemd and OpenRC, and with glibc and musl.

## What it expects

- A static busybox.
- The module folder of the kernel you will start. That kernel must have EROFS (live), dm-crypt (encrypted roots) and the i8042 and USB HID keyboard drivers (the passphrase prompt) built in, not as modules, as the kernels of these systems do.
- For `build-install`, a root filesystem with util-linux's `blkid`, `e2fsck`, `cryptsetup`, `loadkeys` and the console keymaps of kbd.
- On the computer that builds: `sh`, `readelf` (binutils), and `xz` when the kernel's modules are compressed with it.

The cpio archive and its gzip compression are written by recinit itself.

## Building

recinit is part of the [LevitateOS](https://github.com/LevitateOS/LevitateOS) workspace and is built from there. You need Rust 1.93 or newer and a C compiler, on x86_64 Linux.

```sh
git clone --recurse-submodules https://github.com/LevitateOS/LevitateOS.git
cd LevitateOS
cargo build --release -p recinit
./target/release/recinit --help
```

## CLI Usage

### Build Live Initramfs

```bash
recinit build-tiny \
  --modules-dir /lib/modules/$(uname -r) \
  --busybox /usr/bin/busybox \
  --output initramfs.cpio.gz \
  --iso-label MYLINUX \
  --boot-banner "MyLinux initramfs starting..."
```

The init script is `templates/init_tiny.template`, built in; the payload paths
it looks for on the medium are `recinit::live`'s.

That is a release initramfs: its `/init` has no test code. `--test-hooks DIR`
(`TinyConfig::test_hooks`) builds a test initramfs instead: the tree `DIR` is
packed at `/test-hooks`, and `templates/test_hooks.fragment` is rendered into
`/init`, which then copies the tree's contents into the live root (never the
directories' attributes: existing directories keep their modes, new ones are
0755, files and links keep theirs), imports
`boot-injection.env` from a medium labelled `BOOT_INJECT` (a medium that is
there but unreadable stops the boot; no medium boots without one) and writes
its `SSH_AUTHORIZED_KEY(S)` to `/root/.ssh/authorized_keys`. A test initramfs
also needs busybox's `cp` and `find`. recinit checks every `/init` it renders: `sh -n`
parses it, a release one has no `BOOT_INJECT` and no `/test-hooks`, a test one
has both. `recinit::live::test_hook_findings` lists the test hooks in a built
archive, and `test_hook_findings_in` in one read from memory, such as the
`.initrd` section of a UKI (the release media gate uses both).

### Build Install Initramfs

One busybox `/init` (`templates/init_installed.template`) boots every installed
system. When the rootfs has `recinit-boot` (tools/recboot, a static program),
`/init` starts it as process 1 and it does all that follows; without it the
script does the same itself. It loads the storage modules, finds `root=PARTUUID|UUID|LABEL=` (with
a deadline), runs `e2fsck -p` on ext2/3/4, mounts read-only and `switch_root`s
to `/sbin/init`. The check of the root and of `/var` has no time limit; one
that still runs after 5 seconds says on the screen that it may take long and
the computer must not be switched off. When the passphrase of the
root or of /var is not given (the tries are used up, or the input ends), the computer restarts.
Any other failure reboots when the command
line has `rd.emergency=reboot` and opens a shell otherwise. `blkid`
(util-linux), `e2fsck` and `cryptsetup` are copied from `--rootfs` with their
libraries, found through each binary's own ELF interpreter, so the rootfs may
be glibc or musl. dm-crypt needs no module (it is built into the kernel),
and no LVM. The rootfs's console keymaps are compiled with its own `loadkeys`
to `/usr/share/recinit/kmaps/<name>.bmap`, for `recinit.keymap=<name>`.

An encrypted root is asked for on the screen (`tty0`) and on every `console=`
at once; the first right passphrase or recovery key counts, and each console
has six tries. With a `recinit.keymap=` other than `us`, every other try on the
screen uses the US layout and says so: the installer asks for the passphrase
before it asks for the keyboard layout.

```bash
recinit build-install \
  --rootfs /path/to/rootfs-staging \
  --busybox /usr/bin/busybox \
  --modules-dir /path/to/rootfs-staging/usr/lib/modules/6.12.0 \
  --output initramfs-installed.img
```

The init treats the root in one of two ways, by the kernel command line:

- With `recab.immutable` (an A/B install, boot protocol v4) the booted root is
  locked. The init refuses `rootflags=rw`, sets the root's block device
  read-only and mounts it read-only. The root marker
  `/usr/lib/recab/immutable` has three fields, `<A|B> PARTUUID=<var>
  PARTUUID=<other root>`: it names which root this is, the shared `/var` and
  the other root. `/var` is mounted read-write, with shared homes, `/run` and
  `/tmp`. The other root is unlocked: the init makes its block device writable,
  checks it (at most 60 seconds) and mounts it read-write at
  `/run/recab/other`. If the other root is missing, ambiguous, or cannot be
  checked or mounted, the boot goes on without it.

  `/etc` on an A/B root is the computer's settings, shared by both roots: an
  overlay whose upper is `/var/lib/recab/etc/upper`. After `/var`, the homes,
  `/run` and `/tmp` are mounted, and before the other root, the init:

  1. binds the booted root, not recursive and read-only, at
     `/run/recab/booted` (recab reads the root there, without `/etc`'s
     overlay or anything else mounted in it); without this bind there is no
     overlay;
  2. creates `upper` and `work` in `/var/lib/recab/etc` when missing;
  3. applies `/var/lib/recab/etc/requests` and removes it: first a
     `restore before-<serial>` or `restore saved-<UTC time>` (the current
     upper moves to `set-aside/<boot id>/upper`, the saved one takes its
     place, the work folder starts empty), then each `reset <path>` (the path is
     set aside). `/var` is written to disk before the requests file is removed.
     A restore that fails with the current settings still in place is logged,
     named on line 2 of `/run/recab/settings` (which says `shared`) and dropped;
  4. sets aside the paths that always come from the root (fstab, os-release,
     recab's `90-recab-immutable.conf` drop-ins) and removes the ones generated
     from it (`ld.so.cache`, `mtab`, `.updated`, `udev/hwdb.bin`, the account
     lock files `group+`, `gshadow+`, `passwd+`, `shadow+` that a stopped write
     left, and the trust store output: `pki/ca-trust/extracted` when the rootfs given to recinit
     has it, else the bundle `ssl/certs/ca-certificates.crt`). It also removes
     the trust store's links directly in `pki/tls/certs` (LevitateOS, EmberOS) or
     `ssl/certs` (AcornOS): entries that are links or whiteouts and are named
     `<8 lowercase hex digits>.<digits>`, in `ssl/certs` also `ca-cert-*.pem`
     or `ca-local-*.pem`. Everything else there, such as a person's own
     certificates, and the folder, stays. An `ssl/certs` that is itself a link
     or a whiteout is removed. A folder there made again after the root's was
     removed hides the root's certificates; `recinit-boot` makes them show
     again, the script init does not.
     "Set aside" moves a path to `/var/lib/recab/etc/set-aside/<boot id>/`
     and lists it in `.recab-moved` there, before the move. When that name is
     taken there (a reset below an earlier one, a reset after a restore, a
     path called `.recab-moved`), it uses `<name>.1`, `<name>.2`, ... and
     lists that name; a taken name never stops the boot. The same holds for
     the restore's `upper`;
  5. mounts `overlay` on `/etc` with `index=off,metacopy=off,redirect_dir=off,xino=off`
     and writes `shared` to `/run/recab/settings`.

  With `recab.settings=temporary` (recab's "shipped settings" entries) steps
  2 to 4 are skipped: the upper and work folders are on `/run`, and the upper
  holds only the stored `passwd`, `group`, `shadow`, `gshadow`, `subuid` and
  `subgid` that are regular files, not empty and (the first three) have a
  `root:` line. A file left out is named on the console and on line 2 of
  `/run/recab/settings`, which says `temporary`. A problem with the settings
  (the bind, the folders, a reset, a restore that leaves the current settings
  out of place, the overlay, no overlay in the kernel)
  never stops the boot: `/etc` stays the root's own, read-only, and
  `/run/recab/settings` says `locked` with the reason on line 2. The names and
  lists are `src/installed.rs` constants, which recab reads too.
- Without it (a mutable install) the one root is mounted with `ro` plus the
  command line's `rootflags=`, and there is no other root.

In both ways, after `e2fsck` and before the root is locked and mounted for the
boot, the init has the set-user-ID and set-group-ID bits given back that Recipe
up to 0.2.0 left out of the files it wrote (`sudo`, `su`, `pkexec`):

1. it mounts the root read-only and looks for `usr/bin/recipe`, Recipe's receipt
   (`usr/lib/recipe/system.json`) and the mark `usr/lib/recipe/modes-checked`.
   With the mark, or without one of the others, it unmounts the root again: that
   is all a root costs after its first boot;
2. otherwise it remounts the root writable and runs the root's own
   `recipe --system --root / repair-modes` through `chroot`, for at most 30
   seconds (5 more until it is killed). Recipe leaves the mark;
3. it syncs and unmounts. Processes left over are killed; a root that still
   cannot be unmounted is remounted read-only and detached.

A problem here is a message, and the boot goes on; a root without the mark is
tried again at the next boot. The one exception is a process that cannot be
killed and holds a file of the root open for writing: then the root cannot be
mounted read-only, and the boot fails as it does for any root it cannot mount. The
other root of an A/B pair is not touched: it is looked through when it boots
itself. A root whose Recipe has no `repair-modes` gets the message at every boot
and is not changed.

The archive records its kernel release; the boot checks the running release and
resolves partitions uniquely. `recab init` refuses an initramfs that is not
this init for boot protocol v4.

`microcode::tailor_initramfs_for_host` makes the copy recab and recupdate put
on one computer's EFI partition: without the other processor vendor's
microcode and the keymaps it does not use, and with zstd in place of gzip. The
unlock step and its keyboard drivers stay, also on a computer without
encryption. The image in a release stays gzip: the recab of 1.2 reads only
that.

The `inspect` feature (on with the default `builder` feature) validates the entire gzip or zstd newc stream, paths,
duplicates, executable init marker/release and trailer, and reports file hashes
and ELF architectures.

## Library Usage

`build_tiny_initramfs(&TinyConfig, verbose)` and
`build_install_initramfs(&InstallConfig, verbose)` do what the two commands do.

## Module Presets

### Live (`LIVE_MODULES`, build-tiny)

Minimal modules for booting from ISO/CD:
Storage drivers (NVMe, SATA, USB, virtio) and ext4/vfat. dm-crypt is built
into the kernel, so no module is needed for LUKS; no LVM, xfs or btrfs.
- Virtio (QEMU support)
- SCSI/CDROM (ISO mounting)
- NVMe/SATA (real hardware)
- Loop, EROFS, overlay (live boot)

### Install (`INSTALL_MODULES`, build-install)

Storage drivers (NVMe, SATA, USB, virtio) and ext4/vfat. dm-crypt is built
into the kernel, so no module is needed for LUKS; no LVM, xfs or btrfs.
Keyboards that need more than the built-in i8042 and USB HID drivers, for the
passphrase prompt: I2C-HID, ASUS, ELAN, Lenovo, RMI and Hyper-V.

## Init Script Templates

Both inits are templates in `templates/`, filled in by the builder. The values
for the live init (the ISO label, the payload paths on the medium, and for a
test initramfs the boot injection names) and the words of the kernel command line come from the live
protocol in `src/live.rs`; the installed init's values come from
`src/installed.rs`.

## Architecture

```
recinit/
├── src/
│   ├── lib.rs       # Public API
│   ├── main.rs      # CLI
│   ├── cpio.rs      # CPIO archive building
│   ├── elf/         # ELF analysis and copying with symlinks
│   ├── modules.rs   # Kernel module presets
│   ├── busybox.rs   # Busybox setup
│   ├── tiny.rs      # Live initramfs builder
│   ├── install.rs   # Install initramfs builder
│   ├── live.rs      # The live-boot protocol (paths, command-line words)
│   └── installed.rs # The installed init's values (boot protocol, A/B check)
└── templates/
    ├── init_tiny.template       # Live init
    ├── test_hooks.fragment      # Test hooks, in a test medium's live init only
    └── init_installed.template  # Installed-system init
```

## License

[MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), whichever you prefer.
