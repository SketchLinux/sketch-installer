Copies from SketchLinux/sketch, branch `claude/hardware-rules` (commit d342ca3):

- `hardware/*.toml`: the distribution's hardware tables. The installer reads the real ones with
  `--hardware-rules <sketch>/hardware`; these copies are for the tests and the dry run.
- `reports/*.json`: the example nixos-facter reports of the distribution's checks, for the tests and the
  sample machines of the dry run.

Update them together with the distribution's tables.
