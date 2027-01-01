{
  lib,
  rustPlatform,
  pkg-config,
  wrapGAppsHook3,
  gtk3,
  webkitgtk_4_1,
  librsvg,
  libjpeg_turbo,
  nodejs,
  importNpmLock,
  grim,
  wtype,
  onnxruntime,
  makeDesktopItem,
  copyDesktopItems,
  bash,
}:

rustPlatform.buildRustPackage {
  pname = "waytok";
  version = "0.1.0";
  src = lib.cleanSourceWith {
    src = ../.;
    filter =
      path: type:
      lib.cleanSourceFilter path type
      && !(builtins.elem (baseNameOf path) [
        "target"
        "dist"
        "node_modules"
        "gen"
        ".codex"
        ".agents"
        ".aws"
      ]);
  };
  cargoRoot = "src-tauri";
  buildAndTestSubdir = "src-tauri";
  cargoLock.lockFile = ../src-tauri/Cargo.lock;
  npmDeps = importNpmLock { npmRoot = ../.; };
  nativeBuildInputs = [
    pkg-config
    wrapGAppsHook3
    nodejs
    importNpmLock.npmConfigHook
    copyDesktopItems
  ];
  buildInputs = [
    gtk3
    webkitgtk_4_1
    librsvg
    libjpeg_turbo
  ];
  preBuild = "npm run build";
  preFixup = ''
    gappsWrapperArgs+=(
      --set ORT_DYLIB_PATH "${onnxruntime}/lib/libonnxruntime.so"
      --prefix PATH : "${
        lib.makeBinPath [
          grim
          wtype
          bash
        ]
      }"
    )
  '';
  postInstall = ''
    install -Dm644 src-tauri/icons/icon.png "$out/share/icons/hicolor/256x256/apps/waytok.png"
  '';
  desktopItems = [
    (makeDesktopItem {
      name = "waytok";
      desktopName = "Waytok";
      icon = "waytok";
      exec = "waytok";
      categories = [ "Utility" ];
    })
  ];
  meta = {
    description = "Wayland visual task automation with ONNX detection";
    mainProgram = "waytok";
    platforms = lib.platforms.linux;
  };
}
