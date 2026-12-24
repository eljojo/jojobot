# jojobot — the green bar, written down once.
#
# Run these THROUGH the flake, which is where the toolchain lives:
#
#     nix develop -c make check
#
# The recipes call `cargo` directly rather than shelling out to `nix develop`
# themselves, so running `make` from inside the dev shell doesn't nest a second
# one. That is also why `make` itself is in the shell's inputs.
#
# CI's `refresh-upgrade-fixture` builds the last deployed tag with that tag's
# own flake and toolchain, in an isolated worktree. It is not a local target.

CARGO ?= cargo
# **A cargo that builds the workspace, started without make's flags.** `make paid
# PLAYBOOK=x` hands its recipe MAKEFLAGS with the variable after a double dash, and cargo
# gives a build script the same text as CARGO_MAKEFLAGS; tikv-jemalloc-sys runs make from
# its build script and fails on the -j it finds after the variable. The bar takes the two
# variables out of its own environment; the recipes that start cargo themselves use this.
CARGO_BUILD = env -u MAKEFLAGS -u MFLAGS $(CARGO)

# **A pull-request job runs its bar at a fixed path.** `CI_ROOT=<path>` runs the
# bar through `scripts/ci-root`, which shows this checkout at <path>. The test
# binaries of one pull-request run are compiled by one job (`make bundle`) and
# run by the others, and a binary reads its files by the path it was compiled
# in. Unset, a target runs where it stands.
CI_ROOT ?=
AT_ROOT = $(if $(CI_ROOT),scripts/ci-root $(CI_ROOT) ,)

# **The bar a target runs.** With `BAR_BUNDLE` set the bundle holds the bar
# itself, built from this commit with the rest, and it runs from there: a
# `cargo run` in a job with no earlier build would compile the bar and every
# crate it depends on first. The path is from the checkout root, which is
# where `CI_ROOT` puts the job. Without a bundle the bar is built and run.
BAR = $(if $(BAR_BUNDLE),cargo-target/debug/jojobot-bar,$(CARGO) run -q --locked -p jojobot-bar --)

.DEFAULT_GOAL := help
.PHONY: help check dev report narrow test lint fmt fmt-check build bundle integration rooms room year memory coverage mutants nix-build flake-check argument-coverage paid replay refresh-upgrade-fixture carried snapshot size static

help: ## List the targets
	@grep -hE '^[a-z-]+:.*##' $(MAKEFILE_LIST) \
		| sed -e 's/:.*## / — /' \
		| awk '{ printf "  \033[1m%-12s\033[0m %s\n", $$1, substr($$0, index($$0, "—")) }'

# **The boundary bar.** Run it before a report, before a carry, and before
# anything reaches a review.
#
# It is the default and it stays the default: the whole workspace, every
# suite, every target. The narrow target below covers less, and it is the
# override rather than the rule.
#
# **Runs through `jojobot-bar` rather than calling cargo here directly.**
# `cargo test --workspace` prints thousands of lines, and a caller who pipes
# that through `tail`/`head` to fit its own context keeps the doc-tests and
# the clippy banner — the part that always looks fine — while the suite
# counts, the failing names and the compile status are above the cut.
# `jojobot-bar` runs the same phases with the same flags, writes the whole
# thing to `target/bar/check.log`, and prints a short verdict built from what
# it captured directly rather than from a pipe.
#
# **The test phase runs the test binaries side by side**, eight at a time, and
# runs the same binaries the plain `cargo test --workspace` would. `BAR_JOBS=<n>`
# sets the number; the verdict's `jobs:` line says what it was. Several bars run
# on one machine at once, so raise it for a measurement, not by habit. `make
# test` is still the plain serial workspace run.
# **Every bar run keeps its full output in `target/bar/`**, and its summary prints
# the path: `check.log` for this target, `report.log` for the next, `rooms.log`
# for `make rooms`, and `narrow-<crate>.log` for `make narrow CRATE=<crate>`, for
# example `narrow-jojobot-mcp.log`. A run overwrites the last log of its own name.
check: ## The DONE bar: formatted, green, clippy-clean
	CARGO=$(CARGO) $(AT_ROOT)$(BAR) check

# **The report bar.** What a dev's report runs: the boundary bar less the jobs
# the recorded history lets go. A job leaves only with at least five recorded
# runs, no red in its newest twenty that is not called a flake, and a
# load-discounted median of thirty seconds or more; the upgrade gate never
# leaves. A red counts only when the run's recorded head is contained in `main`:
# the history holds the runs of every line of work, and a red on another line's
# unmerged head is ignored, and so is a red from a run whose tree was dirty;
# the level line counts both. With no history it runs everything the boundary
# bar runs. A carry, a review and a push run `check`, not this.
# **It ends at the first red job.** The jobs still running are killed, no other
# job starts and the lint is skipped, so a push that broke a case is red when
# that job ends. With `BAR_PUSH_BASE` set to the commit a push moved the branch
# from, the jobs of the packages that range touched run first; the same jobs run
# in another order and none is dropped.
report: ## The report bar: check less the slow jobs the history lets go
	CARGO=$(CARGO) $(CARGO) run -q --locked -p jojobot-bar -- report

# **The size check alone**, the first phase of `check`, `report` and `dev`.
# Every tracked text file is measured. A new file over the cap (`size-ratchet.toml`)
# is refused, a red file that grew is named with its growth and not refused (rule
# 741), and a yellow file warns. The limits keep AI context and token use down and
# make growth mindful; they serve the app and never force a worse design. The
# owned markers are checked too: a temporary path names a step, and a GAP marker or
# tripwire names its work item. Growth is read from git against `SIZE_BASE` (a
# revision), else `GITHUB_BASE_REF`; with neither the line says unknown, never ok.
# `SIZE_ARGS=--net` prints the net lines by area, and `--weekly` the weekly number.
SIZE_ARGS ?=
size: ## The size ratchet: no new file over the cap; growth of a red file is named
	CARGO=$(CARGO) $(CARGO) run -q --locked -p jojobot-bar -- size $(SIZE_ARGS)

# The local pre-push gate shares its file and commit scans with dev and narrow.
static: ## Build-free checks: format, size, roster, commit messages, metrics allowlist
	CARGO=$(CARGO) SIZE_BASE=$(or $(SIZE_BASE),$(BASE),main) $(BAR) static

# **The files of every text a model reads.** A tool's description, an argument's
# description, the instructions, the orientation essay, a skill, a teaching and
# the refusal of each error kind are rendered into `crates/jojobot-mcp/served-texts/`,
# one file to a surface, and `make check` fails when the files and the texts
# differ. A commit that changes one of those texts runs this and commits the
# rewritten files with it, so the diff of what models read is in the commit and
# is accepted by name. Size is judged again after the generation attempt, even
# if its narrow run failed; a clean size verdict never erases that failure.
snapshot: ## Rewrite the checked-in files of every text a model reads
	@status=0; \
	SNAPSHOT_UPDATE=1 $(MAKE) narrow CRATE=jojobot-mcp FILTER=every_text_a_model_reads_matches_the_snapshot || status=$$?; \
	SIZE_BASE=$(or $(SIZE_BASE),$(BASE),main) $(MAKE) size || status=$$?; \
	exit $$status

# **The dev bar.** The everyday loop, a level below the report: the cheap size,
# source-roster and commit-message gates, then format, a build and the fast tests
# of the packages the branch touches. The touched packages hold a path that differs
# from the merge base with the base ref (committed, uncommitted or untracked). **The
# packages that depend on them are not tested here**: their tests are the branch
# run's, and the verdict names them and the run to read. A test file counts as
# slow on the history's word, as in the report level, and a file with no
# history runs. It then lints those same packages, whatever the tests said. It
# runs no room and no doc-test, and its verdict names every file and package
# it left out. **Off CI a branch is measured against the remote line it was cut
# from, or `main` when it has none, and `BASE` names another ref**: `make dev
# BASE=forgejo/em-93-base` for a branch built on a release line, whose own commits
# `main` does not hold. **Its last line is its whole wall time**, and a run over five
# minutes says to push and let CI run it; a cold target directory may take
# longer, once.
#
# 🚨 **It is not a boundary run.** A defect that exists only where two packages
# meet, or in a file it skipped, is invisible to it. `make check` is the bar
# before a report or a carry. A diff that touches no package is refused, except
# in the forge's own-crates job (BAR_OWN_CRATES), which passes it and runs nothing.
# Set JOJOBOT_DEV_METRICS_URL to opt dev and narrow into build SLO samples.
# It is off by default; a metrics push never changes the command's exit code.
dev: ## The dev bar: format, build, and the tests and lint of what the branch touched
	CARGO=$(CARGO) $(if $(or $(SIZE_BASE),$(BASE)),SIZE_BASE=$(or $(SIZE_BASE),$(BASE)),) $(if $(BASE),BAR_DEV_BASE=$(BASE),) $(BUILD_GUARD) python3 scripts/build-metrics run dev -- $(CARGO) run -q --locked -p jojobot-bar -- dev

# **The inner loop, scoped to one crate.** Run it between edits.
#
# It checks size, source handles and branch commit messages before any cargo
# phase, then format, that crate's tests and lint. BASE names a base other than main;
# an explicit SIZE_BASE takes precedence, as it does for the boundary bar.
# The size check also sees growth outside the selected crate.
# Without CI's UPGRADE_FIXTURE_DIR, narrow names the deployed-store upgrade cases
# skipped by design. The other upgrade cases still run; selecting only CI cases
# is refused because nothing would run.
#
# **It refuses when no crate is named.** A scoped target that widened to the
# workspace by itself would make the narrow command and the full bar the same
# command, and a person reading either one could not tell which had run.
#
# **The format check covers the workspace and takes under a second.** It is
# here because it is the one class a crate-scoped run cannot see: no
# `cargo test -p` reads formatting, so that failure would wait for the
# boundary.
#
# ⚠️ It is not a replacement for `make check`. A defect that exists only where
# two crates meet is invisible to every scoped run, and that class is what the
# full bar is kept for.
#
# 🚨 **A run that selected nothing is refused, rather than reported as a pass.**
# `cargo test` exits zero over an empty selection, so `0 passed; 0 failed` and a
# green exit code are what a mistyped filter looks like — and the mistake that
# produces it is ordinary: FILTER is a SUBSTRING of a test's full path, so a
# regex written there matches nothing at all.
#
# **So the count is read before the run, and the count decides.** `--list` says
# what the filter selects; none is a caller error and never a legitimate green.
# The check reads a number rather than an exit code, which is the same rule it
# exists to enforce.
#
# ⚠️ **The refusal names the filter when there was one and the crate when there
# was not**, because a mistyped filter and a crate nobody has written tests for
# yet send a reader to different places. **Nothing in this workspace is in the
# second state today**, so that half is for the crate somebody adds next.
#
# 🚨 **A scoped run does not build what a test SPAWNS**, and one crate's tests
# spawn the server as a process rather than calling it. `cargo test -p
# jojobot-exercise` compiles its own cases and drives whatever `jojobot` binary
# was last built, at any commit — so it can report on code nobody under test is
# running. **This target builds the workspace first for that reason**, which
# costs an incremental link and removes the whole class. The rooms also refuse
# a binary older than the sources it is built from, so the two halves agree
# rather than one covering for the other.
#
#     make narrow CRATE=<name> [FILTER=<substring>]
#
# **Runs through `jojobot-bar` too**, for the same reason `check` does: one
# short verdict and the full output at a known path, same suites, same
# flags, same zero-selection guard, only what is printed changes.
#
# **FILTER holds one substring of a test path per call**: `FILTER=a_case`.
# Run several cases with separate calls. **The last line is the run's whole
# wall time**, as `make dev`'s is.
# The guard refuses a target dir that is not this line's own and cleans up after
# a killed build (scripts/build-guard). **Override it only for the two recipe
# tests of the size report**, which run this Makefile in a scratch tree that has
# no guard; a line never sets it.
BUILD_GUARD ?= python3 scripts/build-guard
CRATE ?=
FILTER ?=
narrow: ## The inner loop: one crate's tests and lint, plus the format check
	@test -n "$(CRATE)" || { echo "make narrow needs a crate: make narrow CRATE=<name>"; exit 2; }
	CARGO=$(CARGO) SIZE_BASE=$(or $(SIZE_BASE),$(BASE),main) $(BUILD_GUARD) python3 scripts/build-metrics run narrow -- $(CARGO) run -q --locked -p jojobot-bar -- narrow --crate $(CRATE) $(if $(FILTER),--filter "$(FILTER)",)

# 🚨 **Every target reports, and the count is what a reader takes from it.**
#
# `cargo test` stops after the first failing target. So a run with an early
# failure prints a suite count that is a true statement about what RAN and a
# false impression of what was CHECKED, and nothing on screen says which. Three
# runs on this tree in one day reported 19, 16 and 16 suites ok out of
# forty-one, each of them looking like a mostly-green bar.
#
# **A partial red bar is worse than a plain one**, because the reader believes
# they know which parts are fine. It has already cost a hand-off: an implementer
# was told three failures were not theirs and to carry on, when twenty-two
# suites had not run at all.
#
# ⚠️ **It costs wall-clock on a red run** — the suites after the failure run
# instead of being skipped — and this is the BOUNDARY bar, taken before a
# report, a carry or a review. Paying for the whole answer is the trade the
# inner loop exists to keep you from paying between edits.
#
# ⚠️ **A target that fails to COMPILE still stops the run.** Compilation is not
# a test failure. That run reports no suites rather than a plausible count,
# which is the same defect arriving in a shape a reader cannot misread.
# **`--locked` asks the question the deploy build already asks.** The nix
# package builds with `cargoLock.lockFile = ./Cargo.lock`, which can neither
# rewrite the lock nor reach the network — so a manifest and a lock that
# disagree fail there. Without this flag, `cargo` repairs the disagreement
# silently and the bar never sees it: this is the boundary bar, so it asks
# the same question the artifact it gates is built from.
test: ## Every fast suite (no network)
	$(CARGO_BUILD) test --workspace --no-fail-fast --locked

lint: ## Clippy, warnings fatal
	$(CARGO_BUILD) clippy --workspace --all-targets --locked -- -D warnings -D clippy::large_futures

# `cargo fmt` follows `mod` lines, and no `mod` line names a story file.
STORIES = $(wildcard crates/jojobot/tests/user_stories/*.rs)

fmt: ## Reformat the workspace
	$(CARGO) fmt --all -- $(STORIES)

fmt-check: ## Assert the workspace is formatted, rewriting nothing
	$(CARGO) fmt --all --check -- $(STORIES)

build: ## Build the workspace
	$(CARGO_BUILD) build --workspace --locked

# **The real-dependency gate, and it needs no credentials any more.**
#
# Every store jojobot fronts is a process it spawns itself, so the suites that
# run against a real one need a temporary directory and the binary already in
# the toolchain — which is why they are ordinary `cargo test` cases rather than
# an ignored tier somebody has to remember. `make check` runs them.
#
# This target stays as the name a person reaches for, and it runs the same
# thing rather than pretending there is a second gate.
integration: ## Run the suites against the real store
	$(CARGO_BUILD) test -p jojobot-adapters --test dolt_store --test dolt_contract_parts --test dolt_without_a_home

# **The room suites, which `make check` does not run.** Each stands up a room:
# the shipped server and a store of its own. Which test files are room suites
# is declared once, in `crates/jojobot-exercise/Cargo.toml`, as the targets
# that need the `rooms` feature. Nothing here names one.
#
# `rooms` runs every room suite except the year room. Run it before a report
# when a slice touches a room's own files — `rooms/<name>.md`, its test file —
# or the harness in `crates/jojobot-exercise/src`.
#
# 🚨 **Builds the workspace first.** A room spawns the built `jojobot` binary,
# and `cargo test -p jojobot-exercise` does not rebuild it. Without the build
# an edit to served code is checked against the old binary.
#
# **The rooms run side by side**, through the bar, under the same `BAR_JOBS`
# limit as `make check` (eight by default). Every room runs and none stops
# another; the whole log is `target/bar/rooms.log`.
# **Each room target is named with `--test`, read out of the manifest.** The
# feature alone would also run the harness's unit tests and every test file
# that is not a room suite, which `make check` already runs.
ROOM_TESTS := $(shell awk '/^name = /{n=$$3; gsub(/"/,"",n)} /^required-features = \["rooms"\]/{print n}' crates/jojobot-exercise/Cargo.toml)
rooms: ## Every room suite except the year room
	CARGO=$(CARGO) $(AT_ROOT)$(BAR) rooms $(addprefix --test ,$(ROOM_TESTS))

# **Compile every test binary a pull request runs, once.** The bundle is
# `target/bundle.tar.gz`: the check, rooms and year lanes, each under its own
# features, with the server and the manifest. A job that unpacks it at the
# checkout root and sets `BAR_BUNDLE=target/bundle/manifest.json` runs `make
# check`, `make rooms` or `make year` on those binaries and compiles no test.
bundle: ## Compile the pull-request bar's test binaries into target/bundle.tar.gz
	JOJOBOT_CI_CACHE="$$CARGO_TARGET_DIR" CARGO=$(CARGO) $(AT_ROOT)$(CARGO) run -q --locked -p jojobot-bar -- bundle $(addprefix --room ,$(ROOM_TESTS))

# **One room's suite**, by the name of its test file without the `_room`
# ending: `make room ROOM=year`, `make room ROOM=vault`. A file without that
# ending is named whole, `make room ROOM=piano_lock`. It turns every feature
# on, so it also reaches the year room.
# **A retired room is refused by name.** The manifest lists which rooms run, and
# a room behind the `retired` feature is a replay kept as evidence of an older
# product: `rooms` leaves it out, and so does this target, because `--all-features`
# would run it as if it were live and report a red nobody can act on.
RETIRED_TESTS := $(shell awk '/^name = /{n=$$3; gsub(/"/,"",n)} /^required-features = \["retired"\]/{print n}' crates/jojobot-exercise/Cargo.toml)
ROOM ?=
ROOM_TEST = $(if $(wildcard crates/jojobot-exercise/tests/$(ROOM)_room.rs),$(ROOM)_room,$(ROOM))
room: ## One room's suite: make room ROOM=<name>
	@test -n "$(ROOM)" || { echo "make room needs a room: make room ROOM=<name>"; exit 2; }
	@test -f crates/jojobot-exercise/tests/$(ROOM_TEST).rs || { echo "no test file named $(ROOM)_room or $(ROOM) under crates/jojobot-exercise/tests"; exit 2; }
	@case " $(RETIRED_TESTS) " in *" $(ROOM_TEST) "*) echo "$(ROOM_TEST) is a retired room: a replay of a run from before own fields stayed on their record, kept as evidence and run by no target"; exit 2;; esac
	CARGO=$(CARGO) $(AT_ROOT)$(BAR) rooms --lane $(ROOM) --all-features --test $(ROOM_TEST)

# **The year room, alone.** It is the slowest suite and no other target runs
# it: `rooms` leaves it out and `check` runs no room. Release QA runs it.
year: ## The year room's suite
	$(MAKE) room ROOM=year

# **The memory job's two cases, alone.** Two ignored cases of the boot_measures
# binary: a first boot over the grown store (`BOOT_STORE_DIR`), and a replay that
# makes every entry of a day through the running server, each reporting the
# server's own memory. They take longer than the check lane allows one binary, so
# no other target runs them. They have a deadline of their own
# (`MEMORY_DAY_DEADLINE_SECONDS`) and report: the last line says ok, OVER (exit 3, a
# number reached 4 GiB), FAILED or TIMED OUT, and the job stays informational. With
# `BAR_BUNDLE` they run the check lane's bundled binary.
memory: ## The memory job's cases, the first boot and the whole-day replay: needs BOOT_STORE_DIR, the grown store
	$(AT_ROOT)python3 scripts/memory-day

# **The coverage of the two proof lanes at one head** (rule 767: no coverage lost),
# each with its own summary so its identity is kept: `contract.json` is what
# `make check` runs and `rooms.json` is what `make rooms` runs, each run by the
# bar itself with the instrumented environment inherited, so a lane is covered as
# it really runs (the year room and the retired replays are in neither). Lines,
# regions and branches are all measured. Branch coverage is an unstable compiler
# option, so the stable toolchain is asked for it with RUSTC_BOOTSTRAP. **The
# target dir is this checkout's own**: the runner's shared one holds objects built
# without instrumentation, and a report over them crashes the exporter. The server
# binary a room spawns is built in that same instrumented target, so the rooms'
# coverage reaches the server. A lane whose tests fail still reports; the failure
# is listed in target/coverage/lane-failures and fails the target after both
# reports exist. Slow: the `ledger-runs` workflow runs it, never a dev host.
COVERAGE_BRANCH ?= --branch
coverage: ## Coverage of the contract and rooms lanes: target/coverage/{contract,rooms}.json (COVERAGE_BRANCH= for none)
	rm -rf target/coverage target/llvm-cov-target
	mkdir -p target/coverage
	RUSTC_BOOTSTRAP=1 CARGO='$(CARGO)' CARGO_TARGET_DIR="$$PWD/target/llvm-cov-target" sh -ec '\
		eval "$$($$CARGO llvm-cov show-env --export-prefix $(COVERAGE_BRANCH))"; \
		$$CARGO build --workspace; \
		$(MAKE) check || echo contract >> target/coverage/lane-failures; \
		$$CARGO llvm-cov report --json --summary-only --output-path target/coverage/contract.json; \
		$$CARGO llvm-cov clean --profraw-only; \
		$(MAKE) rooms || echo rooms >> target/coverage/lane-failures; \
		$$CARGO llvm-cov report --json --summary-only --output-path target/coverage/rooms.json; \
		test ! -s target/coverage/lane-failures'

# **The mutation sample against one lane**, from `crates/jojobot-exercise/ledger/mutants.tsv`:
# `make mutants LANE="make rooms" FROM=0 COUNT=8 [BASELINE_RUN=id]`. The killed set goes to
# target/mutants/killed.tsv. It runs the lane once per mutant, so the
# `ledger-runs` workflow runs it, never a dev host.
LANE ?= make rooms
mutants: ## The mutation sample against a lane: make mutants LANE="make rooms" [FROM=n COUNT=m]
	scripts/mutant-sample $(if $(FROM),--from $(FROM),) $(if $(COUNT),--count $(COUNT),) $(if $(BASELINE_RUN),--baseline-run $(BASELINE_RUN),) -- $(LANE)

# `--fallback` (both nix targets): a substituter that answers an error, as the shared
# binary cache did with HTTP 500 for hours on 2026-11-28, builds from source instead of
# failing the run with no verdict of its own.
nix-build: ## The package build, as release QA runs it
	nix build --fallback

# `-L` prints each build's log as it runs, and a build that prints nothing for
# half an hour fails instead of holding a runner in silence.
flake-check: ## The flake's checks, as release QA runs them
	nix flake check -L --fallback --max-silent-time 1800

# **The report `cargo test` swallows.** A passing test's stdout is captured
# and thrown away, so served_arguments_with_no_story_site_are_reported
# (crates/jojobot/tests/argument_coverage.rs) never reaches a reader through
# `make check` or a plain `cargo test` — a lead nobody can see is the failure
# this report exists to end. This target is how a person actually reads it.
argument-coverage: ## Print every served argument the story suite never calls with
	$(CARGO_BUILD) test -p jojobot --test argument_coverage served_arguments_with_no_story_site_are_reported -- --nocapture

# **The third tier, and it is billed.**
#
# The suites above ask whether the code works. This one drives a REAL model
# through the surface as shipped, against an instance built from nothing, and
# asserts over what is in the store afterwards — the one question a scripted
# client cannot ask, because a scripted client is told which verb to call.
#
# It is named for what it costs. It reaches the network, it spends money, and
# `make check` must never run it: nothing here is a `cargo test` case, so it
# happens when somebody types it and at no other time.
#
# **The run is kept.** What a paid run is judged by is the part no assertion
# touches — what the model reached for, what it did not find, what it concluded
# — and that lived on stdout and nowhere else. It is written whole, under
# `transcripts/`, and the run says where it went. TRANSCRIPT=<path> puts it
# somewhere else.
#
#     make paid [PLAYBOOK=<path>] [MODEL=<name>] [TRANSCRIPT=<path>]
PLAYBOOK ?=
MODEL ?=
TRANSCRIPT ?=
paid: build ## Drive a REAL model through a playbook — reaches the network and COSTS MONEY
	$(CARGO_BUILD) build --locked -p jojobot --features room-harness
	$(CARGO_BUILD) run -q --locked -p jojobot-exercise -- \
		$(if $(PLAYBOOK),--playbook $(PLAYBOOK),) $(if $(MODEL),--model $(MODEL),) \
		$(if $(TRANSCRIPT),--transcript $(TRANSCRIPT),)

# **Send a paid run's recorded calls to this build, and list every call whose
# class changed.** No model runs and nothing is billed. It reports and never
# fails: an intended fix changes a class too, and the deploy's notes accept it by
# name. It runs after `make rooms` at a deploy cut, against the newest stream of
# each paid room, kept outside the repository (REPLAY_BASELINES, else the state
# directory). `JOJOBOT_BIN` names another build as the candidate.
#
#     make replay [STREAM=<path>] [ROOM=<name>] [CANDIDATE=<label>]
STREAM ?=
CANDIDATE ?=
replay: build ## Replay a paid run's recorded calls on this build; reports the calls whose class changed
	$(CARGO_BUILD) run -q --locked -p jojobot-exercise --bin replay -- \
		$(if $(STREAM),--stream $(STREAM),) $(if $(ROOM),--room $(ROOM),) \
		$(if $(CANDIDATE),--candidate $(CANDIDATE),)

# CI records the last deployed tag into a cache outside git. An old release
# is never built by the local loop.
REF ?=
DIR ?=
refresh-upgrade-fixture: ## CI only: record the deployed tag at REF into the external cache at DIR
	scripts/refresh-upgrade-fixture $(REF) $(DIR)

# **What a carry would move**, read from the repository and nothing else: this
# checkout's commits that main lacks, main's commits that origin/main lacks (the
# next push), and whether main has moved on since this checkout left it. It runs
# no fetch, so origin/main is whatever the repository already holds.
#
#     make carried
carried: ## What this branch holds past main, what main holds past origin/main, and whether main moved on
	@scripts/carried
