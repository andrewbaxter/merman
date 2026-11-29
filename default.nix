# Builds the merman cli (with the wasm viewer embedded) using crane.
#
#   nix-build          -> result/bin/merman
#   nix-build -A web   -> just the wasm-bindgen output (merman_web.js, merman_web_bg.wasm)
#
# The crates are staged into a tree with only the files the build reads, so
# unrelated changes in the repository don't invalidate the build.
{
  pkgs ? import <nixpkgs> { },
  # The alligatorus compiler, put on the forge's PATH when given.
  alligatorus ? null,
  # Everything the forge's ai sessions (and the forge's own git) can run. Add tools here.
  devTools ? null,
}:
let
  craneSrc = builtins.fetchTarball {
    url = "https://github.com/ipetkov/crane/archive/v0.21.1.tar.gz";
    sha256 = "1ci6p7z9izshqbfg58bba6yvvhldgs4dk2gny6i5xh2z8xl5ckim";
  };
  craneLib = import craneSrc { inherit pkgs; };
  version = "0.1.0";

  # The claude cli the ai pane runs, at whatever version npm currently calls latest.
  claudeCodePlatform =
    {
      x86_64-linux = "linux-x64";
      aarch64-linux = "linux-arm64";
      x86_64-darwin = "darwin-x64";
      aarch64-darwin = "darwin-arm64";
    }
    .${pkgs.stdenv.hostPlatform.system};
  claudeCodeLatest = builtins.fromJSON (
    builtins.readFile (
      builtins.fetchurl "https://registry.npmjs.org/@anthropic-ai/claude-code-${claudeCodePlatform}/latest"
    )
  );
  claudeCode = pkgs.stdenv.mkDerivation {
    pname = "claude-code";
    version = claudeCodeLatest.version;
    src = pkgs.fetchurl {
      url = claudeCodeLatest.dist.tarball;
      hash = claudeCodeLatest.dist.integrity;
    };
    nativeBuildInputs = [ pkgs.autoPatchelfHook ];
    buildInputs = [ pkgs.stdenv.cc.cc.lib ];
    dontStrip = true;
    installPhase = ''
      mkdir -p $out/bin
      install -m755 claude $out/bin/claude
    '';
  };

  # The workspace with only what the build reads.
  stagedSources = pkgs.runCommand "merman-sources" { } ''
    mkdir -p $out/cli/static
    cp ${./Cargo.toml} $out/Cargo.toml
    cp ${./Cargo.lock} $out/Cargo.lock
    cp -r ${./core} $out/core
    cp -r ${./api} $out/api
    cp -r ${./files} $out/files
    cp -r ${./langserver} $out/langserver
    cp -r ${./web} $out/web
    mkdir -p $out/server/static
    cp -r ${./server/src} $out/server/src
    cp ${./server/Cargo.toml} $out/server/Cargo.toml
    cp ${./server/build.rs} $out/server/build.rs
    cp ${./server/static/merman.css} $out/server/static/merman.css
    cp ${./server/static/MaterialSymbolsOutlined-Light.woff2} $out/server/static/MaterialSymbolsOutlined-Light.woff2
    mkdir -p $out/forge/static
    cp -r ${./forge/src} $out/forge/src
    cp ${./forge/Cargo.toml} $out/forge/Cargo.toml
    cp ${./forge/build.rs} $out/forge/build.rs
    cp ${./forge/static/forge.html} $out/forge/static/forge.html
    mkdir -p $out/tool
    cp -r ${./tool/src} $out/tool/src
    cp ${./tool/Cargo.toml} $out/tool/Cargo.toml
    cp -r ${./cli/src} $out/cli/src
    cp ${./cli/Cargo.toml} $out/cli/Cargo.toml
    cp ${./cli/static/demo.html} $out/cli/static/demo.html
    cp ${./cli/static/ide.html} $out/cli/static/ide.html
    cp -r ${./syntaxes} $out/syntaxes
  '';

  webArgs = {
    pname = "merman_web";
    inherit version;
    src = stagedSources;
    cargoLock = ./Cargo.lock;
    cargoExtraArgs = "--locked -p merman_web";
    CARGO_BUILD_TARGET = "wasm32-unknown-unknown";
    doCheck = false;
    nativeBuildInputs = [ pkgs.lld ];
  };
  web = craneLib.buildPackage (
    webArgs
    // {
      cargoArtifacts = craneLib.buildDepsOnly webArgs;
      nativeBuildInputs = [
        pkgs.lld
        pkgs.wasm-bindgen-cli_0_2_121
      ];
      installPhaseCommand = ''
        mkdir -p $out
        wasm-bindgen --target web --no-typescript --out-dir $out --out-name merman_web \
          target/wasm32-unknown-unknown/release/merman_web.wasm
      '';
    }
  );

  # The staged tree plus the built viewer, which the cli embeds.
  stagedSourcesWithWeb = pkgs.runCommand "merman-sources-with-web" { } ''
    cp -r ${stagedSources} $out
    chmod -R u+w $out
    cp ${web}/merman_web.js ${web}/merman_web_bg.wasm $out/server/static/
  '';

  # The webview window (wry/tao) needs gtk and webkitgtk.
  cliNativeBuildInputs = [ pkgs.pkg-config ];
  cliBuildInputs = [
    pkgs.glib
    pkgs.gtk3
    pkgs.webkitgtk_4_1
    pkgs.libsoup_3
    pkgs.dbus
    pkgs.cairo
    pkgs.pango
    pkgs.gdk-pixbuf
    pkgs.atk
    pkgs.xdotool
  ];

  cliArgs = {
    pname = "merman";
    inherit version;
    src = stagedSources;
    cargoLock = ./Cargo.lock;
    cargoExtraArgs = "--locked -p merman";
    cargoTestExtraArgs = "-p merman_core";
    nativeBuildInputs = cliNativeBuildInputs;
    buildInputs = cliBuildInputs;
  };
  cli = craneLib.buildPackage (
    cliArgs
    // {
      src = stagedSourcesWithWeb;
      cargoArtifacts = craneLib.buildDepsOnly cliArgs;
      # The binary launches the webview at runtime, so it needs the gtk
      # environment (gsettings schemas, gdk-pixbuf loaders) wrapped in. The ai
      # pane needs bwrap, and its sandbox claude and merman-tool, on the PATH
      # and, since every binary here lives in the store, the store bound
      # read-only inside it.
      nativeBuildInputs = cliNativeBuildInputs ++ [ pkgs.wrapGAppsHook3 ];
      preFixup = ''
        gappsWrapperArgs+=(--prefix PATH : "${pkgs.bubblewrap}/bin:${claudeCode}/bin:$out/bin" --set MERMAN_SANDBOX_RO /nix/store)
      '';
      passthru = {
        inherit web claudeCode;
      };
    }
  );

  # The forge and merman-tool: no webview, so no gtk.
  forgeArgs = {
    pname = "merman-forge";
    inherit version;
    src = stagedSources;
    cargoLock = ./Cargo.lock;
    cargoExtraArgs = "--locked -p merman_forge -p merman_tool";
    doCheck = false;
  };
  forgeBin = craneLib.buildPackage (
    forgeArgs
    // {
      src = stagedSourcesWithWeb;
      cargoArtifacts = craneLib.buildDepsOnly forgeArgs;
    }
  );
  forgeTools =
    if devTools != null then
      devTools
    else
      with pkgs;
      [
        claudeCode
        bubblewrap
        git
        openssh
        cacert
        curl
        wget
        coreutils
        findutils
        diffutils
        gnugrep
        gnused
        gawk
        gnutar
        gzip
        bzip2
        xz
        zstd
        zip
        unzip
        patch
        which
        file
        less
        procps
        tree
        jq
        ripgrep
        fd
        gnumake
        cmake
        ninja
        meson
        pkg-config
        autoconf
        automake
        libtool
        gettext
        m4
        bison
        flex
        gcc
        binutils
        gdb
        lld
        rustc
        cargo
        rustfmt
        clippy
        rust-analyzer
        wasm-bindgen-cli_0_2_121
        go
        gopls
        python3
        nodejs
        jdk21
        maven
        gradle
        nix
      ]
      ++ pkgs.lib.optional (alligatorus != null) alligatorus;
  forge = pkgs.runCommand "merman-forge-${version}" { nativeBuildInputs = [ pkgs.makeWrapper ]; } ''
    mkdir -p $out/bin
    ln -s ${forgeBin}/bin/merman-tool $out/bin/merman-tool
    makeWrapper ${forgeBin}/bin/merman-forge $out/bin/merman-forge \
      --set PATH ${pkgs.lib.makeBinPath ([ forgeBin ] ++ forgeTools)} \
      --set SSL_CERT_FILE ${pkgs.cacert}/etc/ssl/certs/ca-bundle.crt
  '';
in
# `nix-shell default.nix` (the lint and dev shell) only needs the libraries the crates link, not a build of them.
if pkgs.lib.inNixShell then
  pkgs.mkShell {
    nativeBuildInputs = cliNativeBuildInputs ++ [
      pkgs.lld
      pkgs.wasm-bindgen-cli_0_2_121
      pkgs.git
    ];
    buildInputs = cliBuildInputs;
  }
else
  cli // { inherit forge; }
