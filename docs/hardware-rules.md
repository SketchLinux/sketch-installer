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
the same tables.

The installer reads the tables from the directory given with
`--hardware-rules <dir>`. Without that flag it uses the test copies in
[`data/hardware/`](../data/hardware), and the Kernel sheet says so
("Rules: the installer's test copy").

## Where the hardware comes from

The installer runs `nixos-facter` (as root, or with `sudo -n` when it runs as
another user) and reads its JSON report:

* **Devices:** every item of the report's `hardware` section whose
  `base_class` is `03` (a GPU) or `11` / `12` (an NPU). The installer reads
  the PCI vendor and device ids (`vendor.value`, `device.value`), the class
  (`base_class` and `sub_class`, as four hex digits such as `0300`), the slot
  (`sysfs_bus_id`) and the driver bound now (`driver`). A devicetree device
  has a `compatible` string in place of PCI ids.
* **Model:** `smbios.system.manufacturer` and `smbios.system.product`, and the
  chassis type from `smbios.chassis.chassis_type.name`, in lower case
  (for example `desktop`, `notebook`, `tablet`, `detachable`).

## Device rules: `graphics.toml` and `accelerators.toml`

Each table is a list of `[[rule]]` entries:

```toml
[[rule]]
id = "nvidia-open"
free = false
priority = 20
sets = "hardware.nvidia.open = true"
package = "NVIDIA 580 driver (open kernel modules, NVIDIA user-space libraries)"
match = { vendor = "10de", class = ["0300", "0302"], device_min = "1e00" }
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
| `device_min`, `device_max` | The lowest and highest PCI device id, in hex, both included. |
| `class` | Prefixes of the four-digit hex class: `"03"` is any display controller, `"0302"` only 3D controllers. |
| `compatible` | Devicetree compatible strings, as globs: `*` matches any run of characters (`"qcom,adreno*"`). |

### How a rule is chosen

For each device, the installer collects the rules that match it and sorts
them by `priority`, highest first.

* **Free software only (the default).** The device gets the highest free
  rule. If a non-free rule also matches, the sheet shows it next to the free
  one ("non-free: nvidia-open") and offers the tickbox
  **Proprietary drivers for this hardware**, off by default.
* **Tickbox on.** Every device with a matching non-free rule gets its
  highest non-free rule.
* **Required.** When the highest rule of a device is `required = true`, that
  rule applies without the tickbox: the tickbox is shown checked and locked,
  and its message says the device works only with it.
* **No rule.** The device keeps the distribution's defaults ("no rule:
  generic").

When one display GPU gets a non-free rule and another a free one, the sheet
says that the integrated GPU drives the screen and the other runs on demand
(PRIME offload).

Unknown keys are an error, so a mistake in a table is reported instead of
being ignored.

## Platform rules: `platforms.toml`

Platform rules are free and are applied automatically; they need no tickbox.
The Kernel sheet lists them in Table 2, under the machine model.

```toml
[[rule]]
id = "quirk: strix-halo-display"
sets = "amdgpu display flicker workaround (kernel parameters)"
reason = "Panel self refresh makes the internal display flicker on Strix Halo."
match = { pci = ["1002:1586"] }
```

| Key | Required | Meaning |
| :--- | :--- | :--- |
| `id` | yes | The rule's name, shown as a tag. |
| `sets` | yes | What the rule sets up, in a few words. |
| `match` | yes | Which machines the rule applies to (see below). |
| `reason` | no | Why a quirk is needed; shown under the rule. |
| `nixos_hardware` | no | The nixos-hardware module the rule imports. |

`match` keys, every one that is set must match (a `match` with no key matches
nothing):

| Key | Meaning |
| :--- | :--- |
| `vendor` | A glob on the SMBIOS system manufacturer (`"ASUSTeK*"`). |
| `product` | A glob on the SMBIOS product name (`"*ROG*"`). |
| `chassis` | Chassis types, lower case; any one of them. |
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
