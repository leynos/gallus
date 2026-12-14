# Shared tool, build and width configuration for the repository Makefile.
#
# The Makefile keeps the target graph; this fragment holds the tool paths,
# flag routes and pinned versions so the target list stays readable.

# YAML, workflow and shell lint tools are provisioned by the shared
# install-yaml-lint action in CI and may come from any package manager
# locally. Each target names the missing tool and how to install it.
USER_WHITAKER := $(HOME)/.local/bin/whitaker
USER_BIN_PATH := $(HOME)/.cargo/bin:$(HOME)/.local/bin:$(HOME)/.bun/bin
CARGO ?= cargo
BUILD_JOBS ?=
BUILD_TOOLS_PREFIX ?= $(HOME)/.local
BUILD_TOOLS_PATH = $(BUILD_TOOLS_PREFIX)/bin:$$PATH
# Capability checks report what the machine has; they never install anything.
# Each is overridable so a caller with an equivalent environment can replace it
# without editing the target graph.
CHECK_BUILD_TOOLS ?= PATH="$(BUILD_TOOLS_PATH)" scripts/check-build-tools.sh
CHECK_RUST_TOOLCHAIN ?= PATH="$(BUILD_TOOLS_PATH)" scripts/check-build-tools.sh --toolchain-only
CHECK_COVERAGE_TOOLS ?= PATH="$(BUILD_TOOLS_PATH)" scripts/check-build-tools.sh --coverage-only
YAMLLINT ?= yamllint
ACTIONLINT ?= actionlint
SHELLCHECK ?= shellcheck
TYPOS_CONFIG_BUILDER_VERSION ?= v0.1.3
TYPOS_CONFIG_BUILDER = uv tool run --python 3.14 --from \
	"git+https://github.com/leynos/typos-config-builder.git@$(TYPOS_CONFIG_BUILDER_VERSION)" \
	typos-config-builder
WHITAKER ?= $(or $(shell command -v whitaker 2>/dev/null),$(wildcard $(USER_WHITAKER)),whitaker)
UV ?= uv
# Coverage reuses the same nextest split; NIXIE validates Mermaid diagrams.
COVERAGE_NEXTEST := $(if $(filter nextest run,$(TEST_CMD)),nextest)
NIXIE ?= nixie
# The shared CV-005 checker is pinned by one revision, so a rule fix is a pin
# bump and the generated project never carries its own copy of the rules.
CV005_CONTRACTS_REF ?= 38905b4b2caec5b049438e6dc3f3f6b36c04d2df
CV005_CONTRACTS = $(UV) tool run --python 3.13 \
	--from 'git+https://github.com/leynos/shared-actions@$(CV005_CONTRACTS_REF)\#subdirectory=packages/cv005-contracts' \
	cv005-contracts

