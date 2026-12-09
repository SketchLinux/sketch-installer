# Sketch Installer

The full-screen installer of [Sketch Linux](https://github.com/SketchLinux/sketch).
It boots as the only program on the live image, plays a short film (a pen
draws a paper plane, which flies past Plato's solids, F = ma, E = mc², ENIAC
and attention), and then walks through seven sheets drawn in
the Sketch drawing-sheet style: Operator, Disks, Kernel, Network, Backup,
Review and Install. The install itself needs no network.

## Run it

```sh
nix run github:SketchLinux/sketch-installer -- --windowed --sample zen5
```

Without `--erase-disks` the installer is a **dry run**: it reads the machine
(or, with `--sample`, the sample machine of the design review), walks all
sheets and the whole install, and only logs the commands it would run.
Nothing is written to any disk.

| Flag | What it does |
| :--- | :--- |
| `--erase-disks` | Really install. Only then are disks written. |
| `--sample zen5\|intel\|old\|spark\|snapdragon` | Show a sample machine (dry run only); `--no-tpm`, `--no-wifi` change it. |
| `--start film\|film-page\|film-plato\|…\|film-sketch\|film-handoff\|operator\|…\|review\|install` | Open at one screen; `install` starts the dry-run install with example values. |
| `--example` | Fill in the example values of the design review. |
| `--stick-log-dir DIR` | A writable directory on the stick; the log is copied there when the install fails. |
| `--terminal CMD…` | The terminal the rail opens (default `foot`). |
| `--helper CMD…` | How the root helper is started (default `sudo -n` with the helper of the same package, by its full path). |
| `--hardware-rules DIR` | The distribution's hardware tables. |
| `--signin-browser CMD` | The program that shows a cloud provider's sign-in page, limited to the hosts given with `--allow`. |
| `--inject-fault N` | Make operation N of the dry run fail, to see the failure screen. |

## How it keeps the disks safe

* Nothing is written to a chosen disk before the **point of no return**, which
  the install sheet shows. Before it, the install can be cancelled and the
  disks stay untouched.
* Before that point the installer proves that the install can succeed: it
  reads the disks again (stable name, size, not the installer stick, not
  mounted, not swap, not in an open pool), writes the host files into a
  temporary flake and builds the whole system and the disko scripts offline,
  evaluates the disk plan and checks that the disk script names exactly the
  chosen disks, checks the passphrase and the TPM, and reads the disks a last
  time.
* After it, every step is checked before the next one starts (the pool opens
  with the passphrase, the datasets and `@blank` exist, the closure is
  complete, every ESP has a boot entry). Every step can be run again. After a
  failure the screen says what the disks hold now and offers *Retry this
  step* or *Start over*.
* Every command is logged with its exit code and output. The log is copied
  into the installed system (`/persist/var/log/sketch-install.log`) and onto
  the stick when the install fails.
* The screens run as an ordinary user, never as root. Everything that needs
  root (the hardware report, wiping and partitioning the disks, the pool,
  `nixos-install`, writing under `/mnt`, network test profiles) goes to a
  separate program, `sketch-installer-helper`, as one typed operation at a
  time. The helper knows a fixed list of operations, runs no shell, accepts
  no path outside `/mnt` and the passphrase file, and checks every argument
  again itself. It never runs a program, a system or Nix text its caller
  gives: it takes the host as a typed model (every field checked by type,
  list and character set), renders the host file itself, describes the
  hardware with its own `nixos-facter` run (or a generic `hardware.nix`),
  writes them into a flake of its own under a root-only directory, builds
  the system and the disk scripts itself (offline, with
  the distribution flake fixed when the helper is built), and later runs
  exactly what it built. Its other programs have fixed names, found in a PATH
  fixed when it is built; it clears the caller's environment, and refuses
  writes through links that lead out of `/mnt`.
  At the point of no return the installer *arms* the chosen
  disks: the helper reads them again and gives back a token; every operation
  that writes a disk needs the token and may name only the armed disks, and a
  disk script may name no other disk. The helper logs what it runs to
  `/run/sketch-installer-helper/helper.log`.
* The screens never act on the machine themselves: a backend trait has a real
  implementation (which runs user programs itself and sends the rest to the
  helper), a dry-run implementation and a fault-injecting fake. A test
  injects a failure into every single operation of an install and checks that
  it stops cleanly and never writes a disk after a failure.
* The crate denies `unwrap`, `expect`, `panic!`, `todo!`, `unimplemented!`
  and indexing. A panic anyway is caught: the screen shows a recovery sheet
  and the log keeps what happened.

## What the live image provides

The installer runs as the live image's ordinary user. It starts the helper
of its own package with `sudo -n <package>/bin/sketch-installer-helper`
(change it with `--helper`); the image allows that one program, and nothing
else, to run as root without a password, so every root step goes through the
helper, the hardware report included. The package's `sketchFlake` argument (default `sketch`, the flake
registered on the image) names the distribution flake the helper builds
with. The helper needs `nix`, `nixos-install`,
`nixos-enter`, `nixos-facter`, `zfs`/`zpool` matching the live kernel,
`lsblk`, `wipefs`, `sgdisk`, `udevadm` and `findmnt` in
`/run/current-system/sw/bin`; the installer itself needs `nix`,
`nixos-generate-config` and `mkpasswd`. The image carries the distribution
flake and the closures it builds in its store,
and NetworkManager on the system bus.

## Development

```sh
nix develop -c cargo test
nix develop -c cargo clippy --all-targets
nix build
```

The drawing primitives come from the `sketch-draw` crate of the
[control panel](https://github.com/SketchLinux/sketch-control-panel).

## License

Licensed under either of MIT ([LICENSE-MIT](LICENSE-MIT)) or Apache-2.0
([LICENSE-APACHE](LICENSE-APACHE)) at your option. Installing an operating
system erases disks: the software comes "AS IS", without warranty of any kind,
and the authors are not liable for any damage, including loss of data.
