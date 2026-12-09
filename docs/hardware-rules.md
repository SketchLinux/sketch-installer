# Hardware rules

The installer matches the hardware it finds against three tables of the
distribution, in TOML:

| Table | Applies to |
| :--- | :--- |
| `graphics.toml` | Display controllers (PCI base class `03`) and devicetree GPUs |
| `accelerators.toml` | NPUs (PCI base classes `11` and `12`) and devicetree NPUs |
| `platforms.toml` | The machine as a whole: the SMBIOS model, the chassis, PCI ids |

The tables are data. The installer names no driver and no model in its code;
it only shows what the tables match and writes one switch into the host file.
The distribution applies the matched rules itself, from the same report and
the same tables (`lib/hardware.nix` of SketchLinux/sketch, `dev`); the installer
matches the same way, so the sheet shows what the installed system will do.

The installer reads the tables from the directory given with
`--hardware-rules <dir>`; the live image passes the distribution's
`hardware/` directory. Without that flag it uses copies of the
distribution's tables in [`data/hardware/`](../data/hardware), and the
Kernel sheet says so. [`data/reports/`](../data/reports) holds the example
reports of the distribution's checks; the tests and the sample machines use
both (see [`data/README.md`](../data/README.md)).

## Where the hardware comes from

The installer runs `nixos-facter` (as root, or with `sudo -n` when it runs as
another user) and reads its JSON report:

* **Devices:** every item of the report's `hardware` section, once by its
  `index` (the report lists a device under each of its classes). The
  installer reads the PCI vendor and device ids (`vendor.value`,
  `device.value`), the class (`base_class` and `sub_class`, as four hex
  digits such as `0300`), the slot (`sysfs_bus_id`) and the driver bound now
  (`driver`). nixos-facter gives devicetree devices no `compatible` field; the
  compatible strings come from the module alias
  (`module_alias = "of:N<name>T<type>C<compatible>C<compatible>…"`). This is
  not yet checked against a report from a real ARM machine.
* **Which table:** graphics rules apply to display controllers (class `03`)
  and devicetree devices; accelerator rules to classes `11` and `12` and
  devicetree devices.
* **Model:** `smbios.system.manufacturer` and `smbios.system.product`, and the
  chassis types of the `smbios.chassis` list. hwinfo names chassis types only
  up to 25 (and calls 9 "LapTop"), so the installer and the distribution
  take `chassis_type.value` and use the names of the SMBIOS specification, in
  lower case: `desktop` (3), `laptop` (9), `notebook` (10), `sub notebook`
  (14), `tablet` (30), `convertible` (31), `detachable` (32), `mini pc` (35),
  and so on.

## Device rules: `graphics.toml` and `accelerators.toml`

Each table is a list of `[[rule]]` entries:

```toml
[[rule]]
id = "nvidia-open"
free = false
priority = 80
sets = "NVIDIA open kernel modules and driver"
package = "NVIDIA driver, production branch (open kernel modules, NVIDIA user-space libraries)"
match = { vendor = "10de", class = ["03"], device_min = "1e00" }
```

| Key | Required | Meaning |
| :--- | :--- | :--- |
| `id` | yes | The rule's name, shown as a tag on the sheet and on Review. |
| `sets` | yes | What the rule sets up, in a few words, for the screen. |
| `match` | yes | Which devices the rule applies to (see below). |
| `free` | no, default `true` | `false` for a rule that installs proprietary software. |
| `priority` | no, default `0` | Higher wins when several rules match one device. |
| `required` | no, default `false` | The device works only with this rule. |
| `package` | for non-free rules | What is installed, as the tickbox message names it. |

### `match`

Every key that is set must match. A `match` with none of `vendor`, `devices`,
`class` or `compatible` matches nothing.

| Key | Meaning |
| :--- | :--- |
| `vendor` | The PCI vendor id, in hex (`"10de"`). |
| `devices` | PCI device ids, in hex; any one of them. |
| `device_min`, `device_max` | The lowest and highest PCI device id, in hex, both included. One range per rule; several ranges need several rules. |
| `class` | Prefixes of the four-digit hex class: `"03"` is any display controller, `"0302"` only 3D controllers. |
| `compatible` | Devicetree compatible strings, as globs: `*` matches any run of characters (`"qcom,adreno*"`). |

### How a rule is chosen

For each device, the installer collects the rules that match it and sorts
them by `priority`, highest first; of two rules with the same priority, the
first in the table wins.

* **Free software only (the default).** The device gets the highest free
  rule. If a non-free rule also matches, the sheet shows it next to the free
  one ("non-free: nvidia-open") and offers the tickbox
  **Proprietary drivers for this hardware**, off by default.
* **Tickbox on.** Every device with a matching non-free rule gets its
  highest non-free rule, even when a free rule has a higher priority.
* **Required.** When the highest rule of a device is `required = true`, that
  rule applies without the tickbox: the tickbox is shown checked and locked,
  and its message says the device works only with it.
* **No rule.** The device keeps the distribution's defaults ("no rule:
  generic").

When one GPU gets a non-free rule and another an `integrated` rule, the
sheet says that the integrated GPU drives the screen and the other runs on
demand (PRIME offload).

### Keys that only the distribution reads

The distribution describes them, and how it applies the rules, in
[`hardware/README.md`](https://github.com/SketchLinux/sketch/blob/dev/hardware/README.md)
on its `dev` branch.

The installer accepts these keys, checks their types, and does not use them:

| Key | Tables | Meaning |
| :--- | :--- | :--- |
| `settings` | all | NixOS option values, as a TOML table. |
| `packages` | all | nixpkgs attribute names, for `environment.systemPackages`. |
| `graphics_packages` | device rules | nixpkgs attribute names, for `hardware.graphics.extraPackages`. |
| `nvidia_package` | device rules | A name in `nvidiaPackages` of the kernel. |
| `integrated` | device rules | The GPU is part of the CPU; the installer uses it only to mention PRIME offload. |

Any other key is an error, and so is a key of the wrong type, a non-free rule
without `package`, or an `id` used twice in a table; the error is shown on
the sheet instead of the rules.

## Platform rules: `platforms.toml`

Platform rules are free and are applied automatically; they need no tickbox.
Every rule that matches applies. The Kernel sheet lists them in Table 2,
under the machine model.

```toml
[[rule]]
id = "strix-halo-display"
sets = "amdgpu display flicker workaround (kernel parameter)"
reason = "The internal display flickers with PSR-SU and Panel Replay; amdgpu.dcdebugmask=0x600 turns both off."
match = { pci = ["1002:1586"], chassis = ["laptop", "notebook", "tablet", "convertible", "detachable"] }
```

| Key | Required | Meaning |
| :--- | :--- | :--- |
| `id` | yes | The rule's name, shown as a tag. |
| `sets` | yes | What the rule sets up, in a few words. |
| `match` | yes | Which machines the rule applies to (see below). |
| `reason` | no | Why a quirk is needed; shown under the rule. |
| `nixos_hardware` | no | The nixos-hardware module the rule imports (`nixosModules.<name>`). |
| `settings`, `packages` | no | Read only by the distribution (above). |

`match` keys, every one that is set must match (a `match` with no key matches
nothing). Globs must match the whole string:

| Key | Meaning |
| :--- | :--- |
| `vendor` | A glob on the SMBIOS system manufacturer (`"ASUSTeK*"`). |
| `product` | A glob on the SMBIOS product name (`"ROG *"`). |
| `chassis` | Chassis types, as the SMBIOS specification names them in lower case (above); any one of them. |
| `pci` | PCI ids as `vendor:device` in hex; matches when any of them is present. |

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
install does not start (a required rule is not blocked this way: the image
for that hardware can carry its drivers).

### When nixos-facter fails

* **On the Kernel sheet:** the section says that no report was given and why,
  and that the hardware is described by a generic `hardware.nix` instead.
* **During the install:** the step "Writing the host files" runs
  `nixos-facter` again. If it fails or prints no usable report, the log says
  so, the installer runs
  `nixos-generate-config --no-filesystems --show-hardware-config`, writes its
  output as `hosts/<host>/hardware.nix`, and the host file imports it
  (`imports = [ ./hardware.nix ];`) without the `hardware.facter` line. A
  `facter.json` left by an earlier attempt is removed, so that the two never
  both exist.
