# How to make a small project with each tool, and what it leaves behind. Used by check.sh.
#
# tool_<name> runs twice: once to begin with, and once after Byebytes removed what it left. So it
# must work when its project is already there. left_<name> says which rule should know which folder.

# ---- Go

tool_go() {
  project go
  [ -f go.mod ] || go mod init example.com/app
  printf 'package main\n\nimport "rsc.io/quote"\n\nfunc main() { println(quote.Hello()) }\n' > main.go
  go get rsc.io/quote
  go build -o /dev/null .
}
left_go() {
  has go-build-cache "$([ $system = windows ] && echo "$local_data/go-build" || echo "$cache/go-build")"
  has go-modules "$HOME/go/pkg/mod"
}

tool_golangci() {
  project golangci
  local release=https://github.com/golangci/golangci-lint
  [ -x "$HOME/go/bin/golangci-lint" ] || get https://golangci-lint.run/install.sh "$work/golangci.sh"
  [ -x "$HOME/go/bin/golangci-lint" ] || sh "$work/golangci.sh" -b "$HOME/go/bin"
  ln -sf "$HOME/go/bin/golangci-lint" "$work/bin/"
  [ -f go.mod ] || go mod init example.com/app
  printf 'package main\n\nfunc main() { println("hi") }\n' > main.go
  golangci-lint run
}
left_golangci() { has golangci-lint-cache "$cache/golangci-lint"; }

# ---- .NET

tool_dotnet() {
  project dotnet bin obj
  [ -f dotnet.csproj ] || dotnet new console --force
  dotnet add package Newtonsoft.Json
  dotnet build
  dotnet build-server shutdown
}
left_dotnet() {
  has dotnet-obj obj
  has dotnet-bin bin
  has nuget-packages "$HOME/.nuget/packages"
}

tool_visualstudio() {
  project visualstudio bin obj .vs
  [ -f App.csproj ] || dotnet new console --name App --output . --force
  [ -f App.sln ] || dotnet new sln --name App --format sln
  dotnet sln App.sln add App.csproj
  local studio
  studio=$("/c/Program Files (x86)/Microsoft Visual Studio/Installer/vswhere.exe" -latest -property productPath)
  MSYS_NO_PATHCONV=1 "$(cygpath -u "${studio%.exe}.com")" App.sln /Build Debug
}
left_visualstudio() { has visual-studio-project .vs; }

# ---- C and C++

tool_cmake() {
  project cmake build cmake-build-debug
  printf 'cmake_minimum_required(VERSION 3.20)\nproject(app C)\nadd_executable(app main.c)\n' > CMakeLists.txt
  echo 'int main(void) { return 0; }' > main.c
  for folder in build cmake-build-debug; do cmake -B $folder && cmake --build $folder; done
}
left_cmake() {
  has cmake-build build
  has clion-build cmake-build-debug
}

tool_meson() {
  project meson builddir
  py meson ninja
  printf "project('app', 'c')\nexecutable('app', 'main.c')\n" > meson.build
  echo 'int main(void) { return 0; }' > main.c
  [ -d builddir ] || meson setup builddir
  meson compile -C builddir
}
left_meson() { has meson-build builddir; }

tool_ccache() {
  project ccache
  # Homebrew would build it from its source on an Intel Mac, which takes most of an hour.
  if ! command -v ccache && [ $system = macos ]; then
    get https://github.com/ccache/ccache/releases/download/v4.14.4/ccache-4.14.4-darwin.tar.gz "$work/ccache.tar.gz"
    tar -xzf "$work/ccache.tar.gz" -C "$work" && cp "$work"/ccache-*-darwin/ccache "$work/bin/"
  fi
  command -v ccache || sudo apt-get install -qy ccache
  echo 'int main(void) { return 0; }' > main.c
  ccache cc -c main.c -o main.o
}
left_ccache() { has ccache "$cache/ccache"; }

tool_sccache() {
  project sccache
  command -v sccache || { [ $system = macos ] && brew install sccache || sudo apt-get install -qy sccache; }
  echo 'fn main() {}' > main.rs
  sccache rustc --crate-name app --crate-type lib --emit=metadata,link --out-dir out main.rs
  sccache --stop-server
}
left_sccache() { has sccache "$([ $system = macos ] && echo "$cache/Mozilla.sccache" || echo "$cache/sccache")"; }

tool_vcpkg() {
  mkdir -p "$work/vcpkg" && cd "$work/vcpkg"
  [ -d .git ] || git clone -q --depth 1 https://github.com/microsoft/vcpkg .
  [ -x vcpkg ] || ./bootstrap-vcpkg.sh -disableMetrics
  ln -sf "$PWD/vcpkg" "$work/bin/"
  ./vcpkg remove zlib
  ./vcpkg install zlib
}
left_vcpkg() {
  has vcpkg-buildtrees buildtrees
  has vcpkg-binaries "$HOME/.cache/vcpkg/archives"
}

tool_conan() {
  project conan
  py conan
  conan profile detect --force
  conan install --requires=zlib/1.3.1 --build=missing
}
left_conan() { has conan-packages "$HOME/.conan2/p"; }

tool_bazel() {
  project bazel
  command -v bazel || ln -s "$(command -v bazelisk)" "$work/bin/bazel"
  touch MODULE.bazel
  printf 'genrule(name = "app", outs = ["app.txt"], cmd = "echo hi > $@")\n' > BUILD.bazel
  bazel build //...
  bazel shutdown
}
left_bazel() { has bazel-output "$cache/bazel"; }

# ---- Flutter and Dart

tool_flutter() {
  project flutter
  if ! command -v flutter; then
    [ -d "$work/flutter-sdk" ] || git clone -q --depth 1 -b stable https://github.com/flutter/flutter "$work/flutter-sdk"
    ln -sf "$work/flutter-sdk/bin/flutter" "$work/flutter-sdk/bin/dart" "$work/bin/"
    export PATH="$work/flutter-sdk/bin:$PATH"
  fi
  [ -d app ] || flutter create --platforms web app
  cd app
  flutter pub get
  flutter build web
}
left_flutter() {
  has flutter-build app/build
  has dart-tool app/.dart_tool
  has pub-cache "$HOME/.pub-cache/hosted"
}

# ---- Ruby and PHP

tool_ruby() {
  project ruby /vendor /tmp /.bundle
  printf 'source "https://rubygems.org"\ngem "bootsnap"\ngem "rack"\n' > Gemfile
  command -v bundle || sudo gem install bundler
  bundle config set --local path vendor/bundle
  bundle install
  # The way config/boot.rb of a Rails app starts it.
  echo 'require "bootsnap"; Bootsnap.setup(cache_dir: "tmp/cache", load_path_cache: true, compile_cache_iseq: true, compile_cache_yaml: true); require "rack"' > boot.rb
  bundle exec ruby boot.rb
}
left_ruby() {
  has ruby-bundle vendor/bundle
  has rails-cache tmp/cache
}

tool_rbenv() {
  project rbenv
  [ -d "$HOME/.rbenv" ] || git clone -q --depth 1 https://github.com/rbenv/rbenv "$HOME/.rbenv"
  [ -d "$HOME/.rbenv/plugins/ruby-build" ] || git clone -q --depth 1 https://github.com/rbenv/ruby-build "$HOME/.rbenv/plugins/ruby-build"
  # This one is not compiled here, which saves ten minutes.
  local version
  version=$("$HOME/.rbenv/bin/rbenv" install --list | grep '^ *truffleruby-[0-9]' | tail -1 | tr -d ' ')
  "$HOME/.rbenv/bin/rbenv" install --skip-existing "$version"
}
left_rbenv() { for version in "$HOME"/.rbenv/versions/*; do has rbenv-versions "$version"; done; }

tool_composer() {
  project composer vendor
  composer require --no-interaction monolog/monolog
}
left_composer() {
  has composer-vendor vendor
  has composer-cache "$([ $system = windows ] && echo "$local_data/Composer" || echo "$cache/composer")"
}

# ---- Elixir and Erlang

tool_elixir() {
  project elixir
  command -v mix || { sudo apt-get update -q; sudo apt-get install -qy elixir erlang-dev erlang-xmerl; }
  mix local.hex --force
  mix local.rebar --force
  [ -d app ] || mix new app
  cd app
  sed -i.bak 's/# {:dep_from_hexpm.*/{:jason, "~> 1.4"}/' mix.exs
  mix deps.get
  mix compile
}
left_elixir() {
  has mix-build app/_build
  has mix-deps app/deps
  has hex-packages "$HOME/.hex/packages"
}

tool_rebar() {
  project rebar _build
  # The newest one from its own site needs a newer Erlang than this machine has.
  command -v rebar3 || { sudo apt-get update -q; sudo apt-get install -qy rebar3; }
  echo '{deps, []}.' > rebar.config
  mkdir -p src
  echo '{application, app, [{vsn, "1"}, {modules, []}, {applications, [kernel, stdlib]}]}.' > src/app.app.src
  printf -- '-module(app).\n-export([hi/0]).\nhi() -> hi.\n' > src/app.erl
  rebar3 compile
}
left_rebar() { has rebar-build _build; }

# ---- Haskell, OCaml, Zig, Elm, Clojure, Scala, Julia

tool_stack() {
  project stack .stack-work
  printf 'name: app\nversion: 0.1.0\nlibrary:\n  source-dirs: src\n  dependencies: base\n' > package.yaml
  mkdir -p src
  printf 'module App where\n\nhi :: Int\nhi = 1\n' > src/App.hs
  # A resolver for the compiler that is already here, so nothing big is downloaded.
  printf 'snapshot: ghc-%s\npackages: [.]\n' "$(ghc --numeric-version)" > stack.yaml
  stack build --system-ghc --no-install-ghc
}
left_stack() { has haskell-stack-work .stack-work; }

tool_cabal() {
  project cabal dist-newstyle
  printf 'cabal-version: 2.4\nname: app\nversion: 0.1.0.0\nlibrary\n  exposed-modules: App\n  hs-source-dirs: src\n  build-depends: base, split\n  default-language: Haskell2010\n' > app.cabal
  mkdir -p src
  printf 'module App where\n\nimport Data.List.Split (splitOn)\n\nhi :: [String]\nhi = splitOn "," "a,b"\n' > src/App.hs
  cabal update
  cabal build
}
left_cabal() {
  has haskell-cabal-build dist-newstyle
  has cabal-packages "$([ -d "$HOME/.cabal/packages" ] && echo "$HOME/.cabal/packages" || echo "$HOME/.cache/cabal/packages")"
}

tool_dune() {
  project dune _build
  command -v dune || sudo apt-get install -qy ocaml-dune ocaml
  echo '(lang dune 3.0)' > dune-project
  echo '(executable (name main))' > dune
  echo 'let () = print_endline "hi"' > main.ml
  dune build
}
left_dune() { has dune-build _build; }

tool_zig() {
  project zig .zig-cache zig-out
  py ziglang
  printf '#!/bin/sh\nexec "%s" -m ziglang "$@"\n' "$(command -v python)" > "$work/bin/zig"
  chmod +x "$work/bin/zig"
  [ -f build.zig ] || zig init
  zig build
}
left_zig() {
  has zig-cache .zig-cache
  has zig-global-cache "$HOME/.cache/zig"
}

tool_elm() {
  project elm elm-stuff node_modules
  [ -f package.json ] || npm init -y
  npm install elm
  [ -f elm.json ] || echo y | npx elm init
  printf 'module Main exposing (main)\n\nimport Html\n\n\nmain =\n    Html.text "hi"\n' > src/Main.elm
  npx elm make src/Main.elm --output=main.js
}
left_elm() { has elm-stuff elm-stuff; }

tool_clojure() {
  project clojure .cpcache
  if ! command -v clojure; then
    get https://github.com/clojure/brew-install/releases/latest/download/linux-install.sh "$work/clojure.sh"
    sudo bash "$work/clojure.sh"
  fi
  echo '{:deps {org.clojure/data.json {:mvn/version "2.5.0"}}}' > deps.edn
  clojure -M -e '(println 1)'
}
left_clojure() { has clojure-classpath .cpcache; }

tool_scala() {
  project scala target
  if [ ! -x "$work/bin/sbt" ]; then
    get https://github.com/coursier/coursier/releases/latest/download/cs-x86_64-pc-linux.gz "$work/cs.gz"
    gunzip -c "$work/cs.gz" > "$work/bin/cs"
    chmod +x "$work/bin/cs"
    cs install --install-dir "$work/bin" sbt
  fi
  mkdir -p project
  echo 'scalaVersion := "3.3.4"' > build.sbt
  echo 'object Main { def main(args: Array[String]): Unit = println("hi") }' > Main.scala
  sbt compile
}
left_scala() {
  has sbt-target target
  has coursier-cache "$cache/coursier/v1"
}

tool_julia() {
  project julia
  julia -e 'using Pkg; Pkg.add("JSON"); using JSON; println(JSON.json([1]))'
}
left_julia() { has julia-compiled "$HOME/.julia/compiled"; }

# ---- Godot

tool_godot() {
  project godot .godot
  if [ ! -x "$work/bin/godot" ]; then
    get https://github.com/godotengine/godot/releases/download/4.5-stable/Godot_v4.5-stable_linux.x86_64.zip "$work/godot.zip"
    unzip -qo "$work/godot.zip" -d "$work"
    mv "$work"/Godot_v4.5-stable_linux.x86_64 "$work/bin/godot"
  fi
  printf 'config_version=5\n\n[application]\n\nconfig/name="app"\n' > project.godot
  echo '<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><rect width="8" height="8" fill="red"/></svg>' > icon.svg
  godot --headless --import
}
left_godot() { has godot-imports .godot/imported; }

# ---- JavaScript

package() { [ -f package.json ] || echo '{ "name": "app", "version": "1.0.0", "private": true, "scripts": { "build": "vite build" } }' > package.json; }

tool_npm() {
  project npm node_modules dist
  package
  # GitHub's Windows machines keep it on another disk. This is where npm puts it for everyone else.
  [ $system != windows ] || export npm_config_cache="$LOCALAPPDATA\\npm-cache"
  npm install vite
  echo '<script type="module" src="/main.js"></script>' > index.html
  echo 'console.log(1)' > main.js
  npm run build
}
left_npm() {
  has node-modules node_modules
  has web-build-output dist
  has npm-cache "$([ $system = windows ] && echo "$local_data/npm-cache/_cacache" || echo "$HOME/.npm/_cacache")"
}

tool_next() {
  project next node_modules .next
  [ -f package.json ] || echo '{ "name": "app", "private": true }' > package.json
  npm install next react react-dom
  mkdir -p app
  echo 'export default function Layout({ children }) { return <html><body>{children}</body></html>; }' > app/layout.js
  echo 'export default function Page() { return <p>hi</p>; }' > app/page.js
  npx next build
}
left_next() { has nextjs .next; }

tool_frameworks() {
  project frameworks
  # One folder of each kind that is quick to make.
  mkdir -p svelte turbo
  ( cd svelte; [ -f package.json ] || npx --yes sv create --template minimal --types ts --no-add-ons --no-install . ; npm install; npx vite build )
  cd turbo
  [ -f package.json ] || echo '{ "name": "app", "private": true, "packageManager": "npm@11.0.0", "scripts": { "build": "echo hi" } }' > package.json
  printf 'node_modules\n.turbo\n' > .gitignore
  npm install turbo
  echo '{ "tasks": { "build": {} } }' > turbo.json
  npx turbo run build
}
left_frameworks() {
  has web-framework-output svelte/.svelte-kit
  has web-framework-output turbo/.turbo
}

tool_yarn() {
  project yarn node_modules
  package
  [ -x "$work/yarn1/node_modules/.bin/yarn" ] || npm install --prefix "$work/yarn1" yarn@1
  "$work/yarn1/node_modules/.bin/yarn" add left-pad
}
left_yarn() { has yarn-cache "$([ $system = windows ] && echo "$local_data/Yarn/Cache" || { [ $system = macos ] && echo "$cache/Yarn" || echo "$cache/yarn"; })"; }

tool_berry() {
  project berry node_modules .yarn
  package
  [ -x "$work/yarn4/node_modules/.bin/yarn" ] || npm install --prefix "$work/yarn4" @yarnpkg/cli-dist
  touch yarn.lock
  echo 'nodeLinker: node-modules' > .yarnrc.yml
  YARN_ENABLE_IMMUTABLE_INSTALLS=false "$work/yarn4/node_modules/.bin/yarn" add left-pad
}
left_berry() { has yarn-berry-cache "$([ $system = windows ] && echo "$local_data/Yarn/Berry/cache" || echo "$HOME/.yarn/berry/cache")"; }

tool_pnpm() {
  project pnpm node_modules
  package
  [ -x "$work/pnpm-cli/node_modules/.bin/pnpm" ] || npm install --prefix "$work/pnpm-cli" pnpm
  rm -rf node_modules
  "$work/pnpm-cli/node_modules/.bin/pnpm" add left-pad
}
left_pnpm() { has pnpm-store "$([ $system = windows ] && echo "$local_data/pnpm/store" || { [ $system = macos ] && echo "$HOME/Library/pnpm/store" || echo "$HOME/.local/share/pnpm/store"; })"; }

tool_bun() {
  project bun node_modules
  package
  [ -x "$work/bun-cli/node_modules/.bin/bun" ] || npm install --prefix "$work/bun-cli" bun
  rm -rf node_modules
  "$work/bun-cli/node_modules/.bin/bun" add left-pad
}
left_bun() { has bun-cache "$HOME/.bun/install/cache"; }

tool_deno() {
  project deno
  [ -x "$work/deno-cli/node_modules/.bin/deno" ] || npm install --prefix "$work/deno-cli" deno
  echo 'import "npm:left-pad@1.3.0"; import "jsr:@std/assert@1";' > main.ts
  "$work/deno-cli/node_modules/.bin/deno" cache main.ts
}
left_deno() { has deno-cache "$([ $system = windows ] && echo "$local_data/deno" || echo "$cache/deno")"; }

tool_browsers() {
  project browsers node_modules
  package
  npm install playwright puppeteer cypress
  npx playwright install chromium-headless-shell
  npx puppeteer browsers install chrome-headless-shell
  npx cypress install
}
left_browsers() {
  local base=$([ $system = windows ] && echo "$local_data" || echo "$cache")
  for one in "$base"/ms-playwright/chromium*; do has playwright-browsers "$one"; done
  has puppeteer-browsers "$HOME/.cache/puppeteer"
  for one in "$base"/Cypress$([ $system = windows ] && echo /Cache)/*.*.*; do has cypress-browsers "$one"; done
}

tool_nx() {
  project nx node_modules .nx
  [ -f package.json ] || echo '{ "name": "app", "version": "1.0.0", "private": true, "scripts": { "build": "echo hi" } }' > package.json
  echo '{ "targetDefaults": { "build": { "cache": true } } }' > nx.json
  echo '{ "name": "app" }' > project.json
  npm install nx
  NX_DAEMON=false npx nx run app:build
}
left_nx() { has nx-cache .nx; }

tool_wrangler() {
  project wrangler node_modules .wrangler
  package
  npm install wrangler
  echo '{ "name": "app", "main": "main.js", "compatibility_date": "2026-01-01" }' > wrangler.jsonc
  echo 'export default { fetch() { return new Response("hi"); } }' > main.js
  npx wrangler deploy --dry-run
}
left_wrangler() { has wrangler .wrangler; }

tool_cdk() {
  project cdk
  mkdir -p app && cd app
  [ -f cdk.json ] || npx --yes aws-cdk init app --language javascript --generate-only
  npm install
  npx --yes aws-cdk synth
}
left_cdk() { has cdk-out app/cdk.out; }

tool_node_versions() {
  project node_versions
  [ -d "$HOME/.nvm" ] || git clone -q --depth 1 https://github.com/nvm-sh/nvm "$HOME/.nvm"
  ( set +e; unset PREFIX NPM_CONFIG_PREFIX; export NVM_DIR="$HOME/.nvm"; . "$HOME/.nvm/nvm.sh"; nvm install 22 )
  [ -x "$work/bin/fnm" ] || { get "https://github.com/Schniz/fnm/releases/latest/download/fnm-$([ $system = macos ] && echo macos || echo linux).zip" "$work/fnm.zip"; unzip -qo "$work/fnm.zip" -d "$work/bin"; chmod +x "$work/bin/fnm"; }
  fnm install 22
  [ -x "$work/bin/mise" ] || { get https://mise.run "$work/mise.sh"; MISE_INSTALL_PATH="$work/bin/mise" sh "$work/mise.sh"; }
  mise install node@22
}
left_node_versions() {
  for one in "$HOME"/.nvm/versions/node/v*; do has nvm-versions "$one"; done
  for one in "$HOME"/.local/share/fnm/node-versions/v*; do has fnm-versions "$one"; done
  has mise-versions "$HOME/.local/share/mise/installs/node"
}

# ---- Python

tool_python() {
  project python .venv .pytest_cache .mypy_cache .ruff_cache
  echo 'pytest' > requirements.txt
  echo 'def test_one(): assert True' > test_one.py
  [ -d .venv ] || python3 -m venv .venv || python -m venv .venv
  local bin=.venv/bin
  [ $system = windows ] && bin=.venv/Scripts
  "$bin/python" -m pip install -q pytest mypy ruff
  "$bin/python" -m pytest
  "$bin/python" -m mypy test_one.py
  "$bin/python" -m ruff check
}
left_python() {
  has python-venv .venv
  for one in .pytest_cache .mypy_cache .ruff_cache; do has python-tool-caches $one; done
  has pip-cache "$([ $system = windows ] && echo "$local_data/pip/Cache" || echo "$cache/pip")"
}

tool_poetry() {
  project poetry
  py poetry
  printf '[project]\nname = "app"\nversion = "0.1.0"\nrequires-python = ">=3.10,<4"\ndependencies = ["idna"]\n\n[tool.poetry]\npackage-mode = false\n' > pyproject.toml
  poetry lock
  poetry install
}
left_poetry() {
  local base=$([ $system = windows ] && echo "$local_data/pypoetry/Cache" || echo "$cache/pypoetry")
  has poetry-cache "$base/cache"
  for one in "$base"/virtualenvs/*/; do has poetry-environments "${one%/}"; done
}

tool_uv() {
  project uv .venv
  py uv
  [ -f pyproject.toml ] || uv init --bare
  uv add idna
}
left_uv() { has uv-cache "$([ $system = windows ] && echo "$local_data/uv/cache" || echo "$HOME/.cache/uv")"; }

tool_precommit() {
  project precommit
  py pre-commit
  printf 'repos:\n  - repo: https://github.com/pre-commit/pre-commit-hooks\n    rev: v5.0.0\n    hooks:\n      - id: check-yaml\n' > .pre-commit-config.yaml
  pre-commit install-hooks
}
left_precommit() { has pre-commit "$HOME/.cache/pre-commit"; }

tool_conda() {
  project conda
  if [ ! -d "$HOME/miniforge3" ]; then
    get "https://github.com/conda-forge/miniforge/releases/latest/download/Miniforge3-$(uname)-$(uname -m).sh" "$work/miniforge.sh"
    bash "$work/miniforge.sh" -b -p "$HOME/miniforge3"
  fi
  [ -d "$HOME/miniforge3/envs/science" ] || "$HOME/miniforge3/bin/conda" create -qy -n science zlib
}
left_conda() {
  has conda-packages "$HOME/miniforge3/pkgs"
  has conda-environments "$HOME/miniforge3/envs/science"
}

tool_models() {
  project models
  py huggingface_hub numpy
  python -c 'from huggingface_hub import snapshot_download; snapshot_download("hf-internal-testing/tiny-random-bert")'
  python -m pip install -q torch --index-url https://download.pytorch.org/whl/cpu
  python -c 'import torch; torch.hub.load_state_dict_from_url("https://download.pytorch.org/models/squeezenet1_1-b8a52dc0.pth")'
}
left_models() {
  for one in "$HOME"/.cache/huggingface/hub/models--*; do has huggingface-models "$one"; done
  has torch-hub "$HOME/.cache/torch/hub"
}

tool_ollama() {
  project ollama
  if ! command -v ollama; then
    get https://ollama.com/install.sh "$work/ollama.sh"
    sh "$work/ollama.sh"
    # The installer starts it as another user, who keeps models somewhere else.
    sudo systemctl disable --now ollama || true
  fi
  ollama serve > "$work/ollama-serve.log" 2>&1 &
  local server=$!
  sleep 5
  ollama pull all-minilm:22m
  kill $server
}
left_ollama() { has ollama-models "$HOME/.ollama/models"; }

# ---- Java, Kotlin and Android

tool_gradle() {
  project gradle build .gradle
  if [ ! -f gradlew ]; then
    gradle init --type java-library --dsl kotlin --project-name app --package app --no-split-project --no-incubating --overwrite --java-version 17 --test-framework junit-jupiter
    printf 'build\n.gradle\n' > .gitignore
  fi
  ./gradlew build --no-daemon
}
left_gradle() {
  local folder=.
  [ -d lib/build ] && folder=lib
  has gradle-build $folder/build
  has gradle-project-cache .gradle
  has gradle-caches "$HOME/.gradle/caches"
  for one in "$HOME"/.gradle/wrapper/dists/gradle-*; do has gradle-versions "$one"; done
}

tool_maven() {
  project maven target
  [ -d app ] || mvn -q -B archetype:generate -DgroupId=app -DartifactId=app -DarchetypeArtifactId=maven-archetype-quickstart -DarchetypeVersion=1.5
  cd app
  mvn -q -B compile
}
left_maven() { has maven-repository "$HOME/.m2/repository"; }

tool_android() {
  project android
  local manager="$ANDROID_HOME/cmdline-tools/latest/bin/sdkmanager"
  # The rules look where Android Studio puts it, or where ANDROID_HOME says.
  { yes || true; } | "$manager" 'system-images;android-34;default;x86_64'
  mkdir -p app && cd app
  if [ ! -f settings.gradle.kts ]; then
    printf 'pluginManagement { repositories { google(); mavenCentral(); gradlePluginPortal() } }\ndependencyResolutionManagement { repositories { google(); mavenCentral() } }\n' > settings.gradle.kts
    printf 'plugins { id("com.android.library") version "8.7.3" }\nandroid {\n  namespace = "app"\n  compileSdk = 35\n  ndkVersion = "%s"\n  defaultConfig { minSdk = 24; ndk { abiFilters += "x86_64" } }\n  externalNativeBuild { cmake { path = file("CMakeLists.txt") } }\n}\n' "$(ls "$ANDROID_HOME/ndk" | tail -1)" > build.gradle.kts
    printf 'cmake_minimum_required(VERSION 3.22)\nproject(app C)\nadd_library(app SHARED main.c)\n' > CMakeLists.txt
    echo 'int hi(void) { return 1; }' > main.c
    printf 'build\n.gradle\n.cxx\n' > .gitignore
    gradle wrapper --gradle-version 8.11.1
  fi
  ./gradlew assembleDebug --no-daemon
}
left_android() {
  has android-ndk "$ANDROID_HOME/ndk/$(sed -n 's/.*ndkVersion = "\(.*\)"/\1/p' app/build.gradle.kts)"
  has gradle-build app/build
  has android-native-build app/.cxx
  has android-system-images "$ANDROID_HOME/system-images/android-34"
}

tool_konan() {
  project konan build .gradle .kotlin
  if [ ! -f settings.gradle.kts ]; then
    echo 'rootProject.name = "app"' > settings.gradle.kts
    printf 'plugins { kotlin("multiplatform") version "2.1.0" }\nrepositories { mavenCentral() }\nkotlin { linuxX64 { binaries { executable() } } }\n' > build.gradle.kts
    mkdir -p src/nativeMain/kotlin src/linuxX64Main/kotlin
    echo 'fun main() = println("hi")' > src/linuxX64Main/kotlin/Main.kt
    gradle wrapper --gradle-version 8.11.1
  fi
  ./gradlew linkDebugExecutableLinuxX64 --no-daemon
}
left_konan() { has kotlin-native "$HOME/.konan"; }

# ---- Containers and infrastructure

tool_terraform() {
  project terraform .terraform
  printf 'terraform {\n  required_providers {\n    random = { source = "hashicorp/random" }\n  }\n}\n' > main.tf
  if ! command -v terraform; then
    get https://releases.hashicorp.com/terraform/1.13.0/terraform_1.13.0_linux_amd64.zip "$work/terraform.zip"
    unzip -qo "$work/terraform.zip" terraform -d "$work/bin"
  fi
  terraform init
}
left_terraform() { has terraform .terraform; }

tool_pulumi() {
  project pulumi
  pulumi plugin install resource random 4.16.7
}
left_pulumi() { has pulumi-plugins "$HOME/.pulumi/plugins"; }

tool_helm() {
  project helm
  if ! command -v helm; then
    get "https://get.helm.sh/helm-v3.22.2-$([ $system = macos ] && echo darwin || echo linux)-amd64.tar.gz" "$work/helm.tar.gz"
    tar -xzf "$work/helm.tar.gz" -C "$work" && cp "$work"/*-amd64/helm "$work/bin/"
  fi
  helm repo add stable https://charts.helm.sh/stable --force-update
  helm pull stable/redis --untar=false
}
left_helm() { has helm-cache "$cache/helm/repository"; }

tool_minikube() {
  project minikube
  minikube start --download-only --driver=docker
}
left_minikube() { has minikube-cache "$HOME/.minikube/cache"; }

# ---- Rust

tool_rust() {
  project rust target
  [ -f Cargo.toml ] || cargo init --name app
  cargo add itoa
  cargo add --git https://github.com/dtolnay/ryu ryu
  # The next project here gives all projects one shared folder.
  CARGO_TARGET_DIR=target cargo build
  [ $system = windows ] || rustup toolchain install 1.80.0 --profile minimal
}
left_rust() {
  has rust-target target
  has cargo-registry "${CARGO_HOME:-$HOME/.cargo}/registry"
  has cargo-git "${CARGO_HOME:-$HOME/.cargo}/git"
  [ $system = windows ] || for one in "${RUSTUP_HOME:-$HOME/.rustup}"/toolchains/1.80.0-*; do has rust-toolchains "$one"; done
}

tool_rust_shared() {
  project rust_shared
  mkdir -p "${CARGO_HOME:-$HOME/.cargo}"
  printf '[build]\ntarget-dir = "%s"\n' "$HOME/shared-target" > "${CARGO_HOME:-$HOME/.cargo}/config.toml"
  [ -f Cargo.toml ] || cargo init --name app
  cargo build
}
left_rust_shared() { has rust-shared-target "$HOME/shared-target"; }

# ---- Apple

tool_swift() {
  project swift .build
  [ -f Package.swift ] || swift package init --type executable --name app
  if ! grep -q swift-argument-parser Package.swift; then
    swift package add-dependency https://github.com/apple/swift-argument-parser --from 1.5.0
  fi
  swift build
}
left_swift() {
  has swiftpm-build .build
  has swiftpm-cache "$cache/org.swift.swiftpm"
}

tool_xcode() {
  project xcode
  [ -d app ] || cp -R "$work/swift" app
  cd app
  xcodebuild -scheme app -destination 'platform=macOS' build
}
left_xcode() { for one in "$HOME"/Library/Developer/Xcode/DerivedData/app-*; do has xcode-derived-data "$one"; done; }

tool_cocoapods() {
  project cocoapods Pods
  if [ ! -d App.xcodeproj ]; then
    ruby -rxcodeproj -e 'p = Xcodeproj::Project.new("App.xcodeproj"); p.new_target(:application, "App", :ios, "15.0"); p.save' || gem exec -g xcodeproj -- true
    printf "platform :ios, '15.0'\ntarget 'App' do\n  pod 'Alamofire'\nend\n" > Podfile
  fi
  pod install
}
left_cocoapods() {
  has cocoapods Pods
  has cocoapods-cache "$cache/CocoaPods"
}

# ---- Editors and package managers

tool_vscode() {
  project vscode
  if ! command -v code; then
    get 'https://code.visualstudio.com/sha/download?build=stable&os=linux-deb-x64' "$work/code.deb"
    sudo apt-get install -qy "$work/code.deb" xvfb
  fi
  # The window has to open once. It stays open, so it is closed from here.
  timeout 40 xvfb-run -a code --no-sandbox --disable-gpu --wait . || true
  # It downloads nothing if the extension is still there from the first time, even if it was removed.
  rm -rf "$HOME/.vscode/extensions"
  code --install-extension editorconfig.editorconfig --force
}
left_vscode() {
  for one in "$HOME"/.config/Code/CachedData/*; do has vscode-cached-data "$one"; done
  has vscode-extension-downloads "$HOME/.config/Code/CachedExtensionVSIXs"
}

tool_homebrew() {
  project homebrew
  # Not a link, because brew looks for the rest of itself beside the name it was started with.
  if ! command -v brew; then
    printf '#!/bin/sh\nexec /home/linuxbrew/.linuxbrew/bin/brew "$@"\n' > "$work/bin/brew"
    chmod +x "$work/bin/brew"
  fi
  brew fetch --force jq
}
left_homebrew() { has homebrew-cache "$cache/Homebrew"; }

tool_scoop() {
  project scoop
  if [ ! -d "$HOME/scoop" ]; then
    get https://get.scoop.sh "$work/scoop.ps1"
    powershell -NoProfile -ExecutionPolicy Bypass -File "$(cygpath -w "$work/scoop.ps1")" -RunAsAdmin
  fi
  "$HOME/scoop/shims/scoop" uninstall jq || true
  "$HOME/scoop/shims/scoop" install jq
}
left_scoop() { has scoop-cache "$HOME/scoop/cache"; }
