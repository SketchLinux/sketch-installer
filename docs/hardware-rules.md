# Hardware rules

The hardware tables belong to the distribution: `hardware/graphics.toml`,
`hardware/accelerators.toml` and `hardware/platforms.toml` of
[SketchLinux/sketch](https://github.com/SketchLinux/sketch). Their format is
described in `hardware/README.md` there; that README is the one definition
of the schema. The distribution applies the rules itself, from the
nixos-facter report of each host (`sketch.lib.hardware` and its NixOS module).

The installer only shows, on the Kernel sheet, what those rules will do on
this machine, so that the operator can decide about proprietary drivers. Its
matching follows the distribution's `lib/hardware.nix`:

* every device of the report once (by its `index`), with the PCI class and
  subclass as four hex digits, and devicetree compatible strings from an
  `of:` module alias;
* for each device, the matching rule with the highest priority among those
  that are allowed (`free`, `required`, or any rule when proprietary drivers
  are on); the first rule of the table wins a tie;
* for the machine, the same choice within each `group` of `platforms.toml`.

Of the fields of a rule the installer uses `id`, `description` (what the rule
sets up), `priority`, `free`, `required`, `integrated` (to say when two GPUs
share the work with PRIME offload), `group`, `installs` (what a non-free rule
installs, for the tickbox; `description` when it is missing),
`nixos_hardware`, the `reason` of each quirk, and the match keys. Keys it does
not use are ignored; a key of the wrong type is an error, shown on the sheet.

## Where the tables come from

The live image starts the installer with
`--hardware-rules <distribution>/hardware`. Without that flag it uses copies
of the distribution's tables in [`data/hardware/`](../data/hardware), for the
tests and the dry run; the Kernel sheet says which tables it shows.
[`data/reports/`](../data/reports) holds the example reports of the
distribution's checks, which the tests and the sample machines use. Update
both with the distribution's tables (see [`data/README.md`](../data/README.md)).

## The tickbox

**Proprietary drivers for this hardware** is shown when a non-free rule
would apply with it on. It is off by default. When a rule that applies is
both non-free and `required` (the hardware has no free driver), it is checked
and locked. Its message names what the non-free rules install.

## What the installer writes

In `hosts/<host>/default.nix`:

```nix
hardware.facter.reportPath = ./facter.json;
sketch.drivers.nonfree = true;   # only when the tickbox is on or a rule is required
```

and the report itself as `hosts/<host>/facter.json`, in place of a
`hardware.nix`.

With proprietary drivers on, the build that proves the configuration before
any disk is written runs without `--offline`, because the drivers are
downloaded. When the tickbox is on but no network is set up on sheet 4, the
install does not start. A required rule is not blocked this way, because the
image for that hardware can carry its drivers.

## When nixos-facter fails

* **On the Kernel sheet:** the section says that no report was given and why,
  and that the hardware is described by a generic `hardware.nix` instead.
* **During the install:** the step "Writing the host files" runs
  `nixos-facter` again. If it fails or prints no usable report, the log says
  so. The installer then runs
  `nixos-generate-config --no-filesystems --show-hardware-config`, writes its
  output as `hosts/<host>/hardware.nix`, and the host file imports it
  (`imports = [ ./hardware.nix ];`) without the `hardware.facter` line. A
  `facter.json` left by an earlier attempt is removed, so that the two never
  both exist.
