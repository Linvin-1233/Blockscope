# Agent Skills (OpenCode)

This project uses skills installed under `.agents/skills/` (or a compatible path).

## Core Rules

- If a task matches a skill, invoke it with the `skill` tool before acting.
- Skills are located in `.agents/skills/<skill-name>/SKILL.md`.
- Follow the skill workflow strictly; do not partially apply it.
- Never skip required steps such as spec, plan, or test when a skill demands them.

## Intent -> Skill Mapping

Map the user's intent to the matching skill automatically:

- Feature / new functionality -> `spec-driven-development`, then `incremental-implementation` and `test-driven-development`
- Planning / breakdown -> `planning-and-task-breakdown`
- Bug / failure / unexpected behavior -> `debugging-and-error-recovery`
- Code review -> `code-review-and-quality`
- Refactoring / simplification -> `code-simplification`
- API or interface design -> `api-and-interface-design`
- UI work -> `frontend-ui-engineering`

## Execution Model

For every request:

1. Determine if any skill applies (even a small chance).
2. Load the skill with `skill({ name: "<skill-name>" })`.
3. Follow the skill workflow exactly.
4. Only proceed to implementation once required steps are complete.

## Code Style

Formatting and naming follow the language toolchain:

- Rust: `rustfmt`; 4 spaces; functions and variables snake_case; types
  PascalCase; max width 100.
- Markdown, JSON, YAML: Prettier where applicable.

All languages:

- Use `//` comments in code; explain intent, not restate the code.
- No emoji.
- Keep files under 800 lines; split by module when larger.
- Comments may be Chinese for domain intent; keep identifiers English.

## Commands

- Native viewer: `cargo run --release -p blockscope-cli --features viewer --example viewer -- <file.litematic> <jar-or-directory>` (title shows Ray or Overview; Esc exits); append `--offscreen --width 3840 --height 2160 --frames 32` for GPU-completed drag timing.

- Native viewer: `cargo run --release -p blockscope-cli --features viewer --example viewer -- <trusted.litematic> <client.jar>`; the window title shows FPS and FIFO p95. Escape closes it. Add `--width 3840 --height 2160 --frames 96` for a rotating run that closes automatically, or `--offscreen` for one GPU frame without a window.
- Adaptive viewer resolution: add `--adaptive-resolution --target-fps 90` or press R to toggle during use. The title shows the current internal size. Run `cargo test --release -p blockscope-cli --features viewer --example viewer` for the scaling rule.
- Viewer close-up: add `--zoom 150 --yaw 45 --elevation 30 --offscreen --output close.png`; add `--interior` for the focus-plane cut on block-only scenes. In the window scroll to zoom around the center, press I to toggle the cut and Home to reset.
- Navigation coverage: `cargo test --release -p blockscope-render --features gpu --test gpu_navigation -- --nocapture`; private suite: `cargo run --release -p blockscope-cli --features gpu --example drag_bench -- quality fixtures/private` (add `--case synthetic-signs` to isolate a case).
- Navigation timing: `cargo run --release -p blockscope-cli --features gpu --example drag_bench -- time <trusted.litematic> <client.jar> jump` (or `slow`, `fast`).

- Just runner: `just` (list recipes), `just check` (full gate), `just fmt`, `just test`
- Build: `cargo build --workspace`
- Test: `cargo test --workspace`
- Format check: `cargo fmt --all --check`
- Lint: `cargo clippy --workspace --all-targets -- -D warnings`
- Local wasm32 worker build on Apple Silicon with the generated sysroot and rustup's `rust-lld`: `PATH="$(rustup run stable rustc --print sysroot)/lib/rustlib/aarch64-apple-darwin/bin:$PATH" RUSTFLAGS="--sysroot=$PWD/.agent/sysroots/rust-1.100.1-wasm32" cargo build -p blockscope-worker --target wasm32-unknown-unknown`
- Local wasm32 worker Clippy (machine-local only; the `--sysroot` path exists only after generating the local sysroot described in `homebrew-wasm-stdlib.adr.md`): `CARGO_TARGET_DIR="$PWD/target/final-round3" RUSTFLAGS="--sysroot=$PWD/.agent/sysroots/rust-1.100.1-wasm32" cargo clippy -p blockscope-worker --target wasm32-unknown-unknown -- -D warnings`
- Full check: `just check` or `cargo xtask check`
- Repository automation: the `xtask` crate, run as `cargo xtask <command>`
- Local synthetic entity visual report: build both first with `cargo build -p blockscope-cli -p xtask`, then run `target/debug/xtask entity-visual-report --bin target/debug/blockscope --fixtures fixtures/private/synthetic --cases fixtures/private/synthetic/cases.json --output renders/handoff/synthetic --size 512` (use a fresh output directory per run; do not pair a stale debug `xtask` with a newly built CLI)
- Local 1.20.1 remap + layer audit (ignored artifacts only; never commit the tool or jars): download `AutoRenamingTool-2.0.18-all.jar` from `https://maven.neoforged.net/releases/net/neoforged/AutoRenamingTool/2.0.18/` (verify its published SHA-256) into `out/remap-1.20.1/`, then run `java -jar out/remap-1.20.1/AutoRenamingTool-2.0.18-all.jar --input fixtures/private/texture/1.20.1.jar --output out/remap-1.20.1/1.20.1-remapped.jar --map fixtures/private/texture/1.20.1.txt --reverse --ann-fix --ids-fix --src-fix --strip-sigs` (`--strip-sigs` is required with 2.0.18, which keeps codesigning signatures by default and triggers JarVerifier errors on renamed classes), then audit with `cargo xtask entity-version-audit --jar out/remap-1.20.1/1.20.1-remapped.jar --libraries cache/entity-sync/1.20.1 --version 1.20.1`

## Boundaries

- Do not commit Minecraft assets, resource packs, or private `.litematic`
  files.
- Do not copy code or assets from the unlicensed reference repository.
- Keep public protocols versioned; do not leak internal buffers into DTOs.
- Update `tasks/todo.md` as work progresses.
