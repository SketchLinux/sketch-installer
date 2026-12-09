# The installer, built with nixpkgs' rustPlatform.
{
  lib,
  rustPlatform,
  pkg-config,
  makeWrapper,
  libxkbcommon,
  wayland,
  vulkan-loader,
  libGL,
  mkpasswd,
  util-linux,
  gptfdisk,
  rclone,
  callPackage,
  # The web view for the sign-in pages of cloud providers.
  sketch-signin ? callPackage ./signin/package.nix { },
  # The distribution flake the root helper builds the new system with; the
  # live image registers it as `sketch`.
  sketchFlake ? "sketch",
}:

let
  manifest = (lib.importTOML ./Cargo.toml).package;
in
rustPlatform.buildRustPackage {
  pname = manifest.name;
  inherit (manifest) version;

  src = lib.fileset.toSource {
    root = ./.;
    fileset = lib.fileset.unions [
      ./Cargo.toml
      ./Cargo.lock
      ./clippy.toml
      ./src
      ./data
    ];
  };

  cargoLock = {
    lockFile = ./Cargo.lock;
    # The drawing crate comes from the control panel repository.
    allowBuiltinFetchGit = true;
  };

  nativeBuildInputs = [
    pkg-config
    makeWrapper
  ];
  buildInputs = [
    libxkbcommon
    wayland
  ];

  # The root helper clears its environment and finds its programs only here.
  env = {
    SKETCH_HELPER_PATH = "${
      lib.makeBinPath [
        util-linux
        gptfdisk
      ]
    }:/run/wrappers/bin:/run/current-system/sw/bin";
    SKETCH_HELPER_FLAKE = sketchFlake;
  };

  # The tests use the simulated machine only; they touch no disk.
  doCheck = true;

  postFixup = ''
    # Loaded with dlopen by winit and wgpu. The programs that act on disks
    # (zfs, nixos-install, disko's scripts) come from the live system, so
    # that they match its kernel; these are only fallbacks.
    wrapProgram "$out/bin/sketch-installer" \
      --prefix LD_LIBRARY_PATH : "${
        lib.makeLibraryPath [
          wayland
          libxkbcommon
          vulkan-loader
          libGL
        ]
      }" \
      --suffix PATH : "${
        lib.makeBinPath [
          mkpasswd
          util-linux
          gptfdisk
          rclone
          sketch-signin
        ]
      }"

  '';

  meta = {
    description = manifest.description;
    homepage = manifest.repository;
    license = with lib.licenses; [
      asl20
      mit
    ];
    platforms = lib.platforms.linux;
    mainProgram = "sketch-installer";
  };
}
