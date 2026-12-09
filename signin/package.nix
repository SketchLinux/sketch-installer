# sketch-signin: the web view in which the installer shows a cloud
# provider's sign-in page (see sketch-signin.py).
{
  lib,
  stdenvNoCC,
  python3,
  gtk4,
  webkitgtk_6_0,
  glib-networking,
  gobject-introspection,
  wrapGAppsHook4,
  barlow,
  b612,
  makeFontsConf,
}:

let
  python = python3.withPackages (ps: [ ps.pygobject3 ]);
  fonts = makeFontsConf {
    fontDirectories = [
      barlow
      b612
    ];
  };
in
stdenvNoCC.mkDerivation {
  pname = "sketch-signin";
  version = "0.1.0";

  src = lib.fileset.toSource {
    root = ./.;
    fileset = ./sketch-signin.py;
  };

  nativeBuildInputs = [
    gobject-introspection
    wrapGAppsHook4
  ];
  buildInputs = [
    gtk4
    webkitgtk_6_0
    # TLS for the web view.
    glib-networking
  ];

  dontBuild = true;
  installPhase = ''
    runHook preInstall
    mkdir -p $out/bin
    { echo '#!${python.interpreter}'; cat sketch-signin.py; } > $out/bin/sketch-signin
    chmod 755 $out/bin/sketch-signin
    runHook postInstall
  '';

  preFixup = ''
    gappsWrapperArgs+=(--set FONTCONFIG_FILE ${fonts})
  '';

  meta = {
    description = "Web view for the sign-in page of a cloud provider, limited to its hosts";
    license = with lib.licenses; [
      asl20
      mit
    ];
    platforms = lib.platforms.linux;
    mainProgram = "sketch-signin";
  };
}
