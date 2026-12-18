# Development-only width, browser, oracle and proof lanes.
#
# These targets require host-specific browsers, JDKs, or Verus releases and
# are not part of the ordinary commit gates. They are kept in a separate
# fragment so the main Makefile stays within the repository's file-size limit.

# The real-page reference lane is development-only and host-specific. It
# drives the pinned Chrome for Testing release through the matching
# ChromeDriver, so both archives are provisioned under the ignored target
# directory and verified against the committed checksum list. Nothing here is
# a normal build or test dependency.
CHROME_FOR_TESTING_VERSION ?= 159.0.8154.6
CHROME_FOR_TESTING_ROOT ?= target/chrome-for-testing
CHROME_FOR_TESTING_DIR = $(CHROME_FOR_TESTING_ROOT)/$(CHROME_FOR_TESTING_VERSION)
CHROME_FOR_TESTING_SUMS ?= tools/chrome-for-testing/SHA256SUMS
CHROME_FOR_TESTING_BASE = https://storage.googleapis.com/chrome-for-testing-public/$(CHROME_FOR_TESTING_VERSION)/linux64
WIDTH_REFERENCE_TEST := $(if $(filter nextest run,$(TEST_CMD)),$(CARGO) nextest run --test conformance --run-ignored only -E 'test(/^width_reference::/)' $(BUILD_JOBS),$(CARGO) test --test conformance $(BUILD_JOBS) -- --ignored width_reference::)

width-tools: ## Provision the pinned Chrome for Testing browser and driver
	@set -euo pipefail; \
	dir="$(CHROME_FOR_TESTING_DIR)"; \
	if [ -x "$$dir/chrome-linux64/chrome" ] && \
	   [ -x "$$dir/chromedriver-linux64/chromedriver" ]; then \
	  echo "Chrome for Testing $(CHROME_FOR_TESTING_VERSION) is already provisioned."; \
	  exit 0; \
	fi; \
	command -v curl >/dev/null 2>&1 || { \
	  echo "curl is required to provision Chrome for Testing" >&2; exit 1; \
	}; \
	command -v unzip >/dev/null 2>&1 || { \
	  echo "unzip is required to provision Chrome for Testing" >&2; exit 1; \
	}; \
	mkdir -p "$$dir"; \
	tmp="$$(mktemp -d "$$dir/download.XXXXXXXX")"; \
	trap 'rm -rf "$$tmp"' EXIT; \
	curl -fsSL -o "$$tmp/chrome-linux64.zip" \
	  "$(CHROME_FOR_TESTING_BASE)/chrome-linux64.zip"; \
	curl -fsSL -o "$$tmp/chromedriver-linux64.zip" \
	  "$(CHROME_FOR_TESTING_BASE)/chromedriver-linux64.zip"; \
	( cd "$$tmp" && sha256sum -c "$(abspath $(CHROME_FOR_TESTING_SUMS))" ); \
	unzip -qo "$$tmp/chrome-linux64.zip" -d "$$dir"; \
	unzip -qo "$$tmp/chromedriver-linux64.zip" -d "$$dir"; \
	echo "Provisioned Chrome for Testing $(CHROME_FOR_TESTING_VERSION) in $$dir."

# The live adapter lane is development-only. It uses the pinned Chrome for
# Testing release and a project-local agent-browser installation, so it never
# picks up an ambient browser or CLI version.
AGENT_BROWSER_VERSION ?= 0.45.0
AGENT_BROWSER_DIR ?= target/agent-browser-tools
AGENT_BROWSER ?= $(AGENT_BROWSER_DIR)/node_modules/.bin/agent-browser
WIDTH_BROWSER_TEST := $(if $(filter nextest run,$(TEST_CMD)),$(CARGO) nextest run --test conformance --run-ignored only -E 'test(/^width_browser::/)' $(BUILD_JOBS),$(CARGO) test --test conformance $(BUILD_JOBS) -- --ignored width_browser::)

width-agent-browser: ## Provision the pinned agent-browser CLI locally
	@set -euo pipefail; \
	bin="$(abspath $(AGENT_BROWSER))"; \
	if [ ! -x "$$bin" ]; then \
	  command -v npm >/dev/null 2>&1 || { \
	    echo "npm is required to provision agent-browser" >&2; exit 1; \
	  }; \
	  mkdir -p "$(AGENT_BROWSER_DIR)"; \
	  npm install --prefix "$(AGENT_BROWSER_DIR)" --no-audit --no-fund \
	    "agent-browser@$(AGENT_BROWSER_VERSION)"; \
	fi; \
	version="$$("$$bin" --version)"; \
	if [ "$$version" != "agent-browser $(AGENT_BROWSER_VERSION)" ]; then \
	  echo "agent-browser is $$version; expected $(AGENT_BROWSER_VERSION)" >&2; \
	  exit 1; \
	fi; \
	echo "agent-browser $(AGENT_BROWSER_VERSION) is provisioned in $(AGENT_BROWSER_DIR)."

width-browser: width-tools width-agent-browser check-build-tools ## Check fresh browser sessions and isolation
width-browser: export RUSTFLAGS := $(HOST_RUST_FLAGS)
width-browser:
	PATH="$(BUILD_TOOLS_PATH)" $(WIDTH_BROWSER_TEST)

# The adapter's live ownership lane drives the production runner and process
# table through the adapter against a stand-in CLI. It needs no browser, only
# Linux `/proc`, so it runs wherever the host lane is available.
WIDTH_ADAPTER_TEST := $(if $(filter nextest run,$(TEST_CMD)),$(CARGO) nextest run --lib --run-ignored only -E 'test(/width_driver::live::/)' $(BUILD_JOBS),$(CARGO) test --lib $(BUILD_JOBS) -- --ignored width_driver::live::)

width-adapter: check-build-tools ## Check adapter-level process ownership and deadlines
	PATH="$(BUILD_TOOLS_PATH)" $(WIDTH_ADAPTER_TEST)

# The Python boundary is a separate workspace extension. It is built from
# source into an ignored local virtual environment, so ordinary Rust gates do
# not link Python and the package is never installed globally.
PYTHON_VENV ?= target/python-venv
PYTHON_VERSION ?= 3.14
PYTHON_DEV_DEPS ?= python/requirements-dev.txt
PYTHON_TARGET ?= target/python
MATURIN ?= $(PYTHON_VENV)/bin/maturin
WIDTH_PYTHON_ENV = GALLUS_AGENT_BROWSER="$(abspath $(AGENT_BROWSER))" GALLUS_CHROME="$(abspath $(CHROME_FOR_TESTING_DIR)/chrome-linux64/chrome)" GALLUS_SCRATCH="$(abspath target/python-cases)"

width-extension: width-tools width-agent-browser ## Build the local Python extension
	@if [ ! -x "$(PYTHON_VENV)/bin/python" ]; then \
	  command -v $(UV) >/dev/null 2>&1 || { \
	    echo "uv is required to create the Python development environment" >&2; \
	    exit 1; \
	  }; \
	  $(UV) venv --python $(PYTHON_VERSION) "$(PYTHON_VENV)"; \
	fi
	@if [ ! -x "$(MATURIN)" ]; then \
	  $(UV) pip install --python "$(PYTHON_VENV)/bin/python" -r $(PYTHON_DEV_DEPS); \
	fi
	CARGO_TARGET_DIR="$(abspath $(PYTHON_TARGET))" VIRTUAL_ENV="$(abspath $(PYTHON_VENV))" "$(MATURIN)" develop --manifest-path python/Cargo.toml

width-python: width-extension ## Run the Python width checks
	$(WIDTH_PYTHON_ENV) "$(PYTHON_VENV)/bin/python" -m pytest tests/python -q

width-correspondence: width-reference width-extension ## Compare Python and Selenium readings
	$(WIDTH_PYTHON_ENV) "$(PYTHON_VENV)/bin/python" scripts/width_correspondence.py --reference target/width-reference/evidence.json --output target/width-correspondence/report.json
	$(WIDTH_PYTHON_ENV) "$(PYTHON_VENV)/bin/python" scripts/width_correspondence.py --reference target/width-reference/evidence.json --output target/width-correspondence/perturbed.json --perturb-width 722 --expect-failure

width-reference: oracle-build width-tools check-build-tools ## Check a real page through pinned Galen/Selenium
width-reference: export RUSTFLAGS := $(HOST_RUST_FLAGS)
width-reference:
	PATH="$(BUILD_TOOLS_PATH)" $(WIDTH_REFERENCE_TEST)
	@if [ -f target/width-reference/evidence.json ]; then \
	  cat target/width-reference/evidence.json; \
	fi

# The width proof runs the pinned Verus release against a generated file whose
# executable bodies come verbatim from `src/width.rs`. It is a host-only
# acceptance lane: ordinary gates do not run it, matching the Verus guidance to
# keep proofs out of the default test and lint graph until they are stable.
PYTHON ?= python3
VERUS ?= $(or $(shell command -v verus 2>/dev/null),$(firstword $(wildcard $(HOME)/.local/share/cuprum-verus-*/verus/verus)))
VERUS_Z3_PATH ?= $(or $(shell command -v z3 2>/dev/null),$(firstword $(wildcard $(HOME)/.local/opt/z3-*/z3-*/bin/z3)))
WIDTH_PROOF_ENTRY = target/width-verification/width.rs

verify-width: ## Verify the production width kernel with Verus
	@if [ -z "$(strip $(VERUS))" ]; then \
	  echo "Verus is required; install the pinned release or set VERUS=<path>" >&2; \
	  exit 1; \
	fi
	@if [ -z "$(strip $(VERUS_Z3_PATH))" ]; then \
	  echo "Z3 is required; install Z3 4.16 or set VERUS_Z3_PATH=<path>" >&2; \
	  exit 1; \
	fi
	$(UV) run --script scripts/render_width_proof.py --repo-root .
	VERUS_Z3_PATH="$(VERUS_Z3_PATH)" "$(VERUS)" --crate-type lib "$(WIDTH_PROOF_ENTRY)"


test-scripts: ## Run the Python unit tests for development scripts
	$(PYTHON) -m pytest tests/scripts -q
