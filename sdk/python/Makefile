.PHONY: install-deps install-codegen-deps generate-bindings generate-proto generate-all \
        generate-flows pack-archive install test-package test-composite test-grpc test-grpc-no-server dist publish clean \
        publish-check-auth publish-check-version publish-check-dry-run publish-check

# SDK-specific paths (define BEFORE including common.mk)
MAKEFILE_DIR := $(dir $(abspath $(lastword $(MAKEFILE_LIST))))
SDK_ROOT     := $(MAKEFILE_DIR)

# Connectors to test (comma-separated, default: stripe)
CONNECTORS ?= stripe

# Include common SDK build configuration
include $(SDK_ROOT)/../common.mk

# SDK-specific paths continued
GENERATED_OUT    := $(SDK_ROOT)/src/payments/generated
PACKAGE_DIR      := $(ARTIFACTS_DIR)/sdk-python
PACKAGE_NAME     := $(shell python3 -c "t = open('$(SDK_ROOT)/pyproject.toml').read(); print([l.split('=')[1].strip().strip('\"') for l in t.split('\n') if l.startswith('name =')][0])")
PACKAGE_VERSION  := $(if $(VERSION),$(VERSION),$(shell python3 -c "t = open('$(SDK_ROOT)/pyproject.toml').read(); print([l.split('=')[1].strip().strip('\"') for l in t.split('\n') if l.startswith('version =')][0])"))
WHEEL_FILE       := $(PACKAGE_DIR)/$(subst -,_,$(PACKAGE_NAME))-$(PACKAGE_VERSION)-py3-none-any.whl

# Note: BINDGEN is defined in common.mk

# ---------------------------------------------------------------------------
# install-deps
# Installs Python build-time dependencies required for code generation.
# Checks for tool existence before installing. In Nix environments tools are
# provided by the shell so installation is skipped (IN_NIX_SHELL is set).
# Outside Nix, installs grpcio-tools for protoc Python plugin if absent.
# ---------------------------------------------------------------------------
install-deps:
	@command -v python3 >/dev/null 2>&1 || \
		(echo "Error: python3 not found. Install via nix or your system package manager." && exit 1)
	@command -v cargo >/dev/null 2>&1 || \
		(echo "Error: cargo not found. Install Rust via rustup." && exit 1)
	@if [ -z "$${IN_NIX_SHELL:-}" ]; then \
		python3 -c "import grpc_tools" 2>/dev/null || \
			(echo "  → Installing grpcio-tools..." && \
			 pip3 install grpcio-tools --quiet 2>/dev/null || \
			 pip3 install grpcio-tools --user --quiet); \
	fi
	@echo "All required tools present."

# ---------------------------------------------------------------------------
# install-codegen-deps
# Ensures jinja2 etc. are installed before generate-flows (used by CI and local).
# Delegates to sdk/Makefile install-deps (idempotent, skips if present).
# ---------------------------------------------------------------------------
install-codegen-deps:
	@$(MAKE) -C $(REPO_ROOT)/sdk install-deps

# ---------------------------------------------------------------------------
# generate-bindings
# Builds the uniffi-bindgen binary then runs uniffi-bindgen generate.
# uniffi-bindgen lives in its own crate (sdk/codegen/uniffi-bindgen) so the ffi
# library never pulls in the uniffi/cli codegen deps. The output binary lands
# in the same target/<PLATFORM>/release/ directory as before.
# ---------------------------------------------------------------------------
generate-bindings: build-ffi-lib
	@if [ "$(FFI_SKIP_BUILD)" = "1" ] && [ -f "$(BINDGEN)" ]; then \
		echo "Using pre-built uniffi-bindgen: $(BINDGEN)"; \
	else \
		echo "Building uniffi-bindgen..."; \
		cd $(REPO_ROOT) && cargo build -p uniffi-bindgen \
			--profile $(PROFILE) --target $(PLATFORM); \
	fi
	@echo "Generating UniFFI Python bindings from $(LIBRARY)..."
	@mkdir -p $(GENERATED_OUT)
	@cp -f $(LIBRARY) $(GENERATED_OUT)/
	@$(BINDGEN) generate \
		--library $(LIBRARY) \
		--language python \
		--out-dir $(GENERATED_OUT)
	@ls $(GENERATED_OUT)/connector_service_ffi.py > /dev/null 2>&1 || \
		(echo "ERROR: uniffi-bindgen generated no Python files." \
		 "Check that $(LIBRARY) was built with --features uniffi (uniffi::setup_scaffolding)." && exit 1)
	@echo "Python bindings generated in $(GENERATED_OUT)/"

# ---------------------------------------------------------------------------
# generate-proto
# Generates Python protobuf stubs from .proto files into the generated output
# directory, alongside the UniFFI Python bindings.
# Rewrites bare imports to relative package imports so the stubs work correctly
# under the payments package layout.
# ---------------------------------------------------------------------------
generate-proto: install-deps
	@echo "Generating Python protobuf stubs..."
	@mkdir -p $(GENERATED_OUT)
	@python3 -m grpc_tools.protoc \
		-I $(PROTO_DIR) \
		--python_out=$(GENERATED_OUT) \
		$(PROTO_DIR)/common_types.proto $(PROTO_DIR)/domain.proto \
		$(PROTO_DIR)/payment.proto $(PROTO_DIR)/dispute.proto $(PROTO_DIR)/events.proto $(PROTO_DIR)/payouts.proto \
		$(PROTO_DIR)/frm.proto $(PROTO_DIR)/surcharge.proto \
		$(PROTO_DIR)/payment_methods.proto $(PROTO_DIR)/sdk_config.proto $(PROTO_DIR)/typed_fields.proto
	@# TODO: protoc --python_out generates bare imports (e.g. "import payment_methods_pb2")
	@# which break under a package layout. Rewrite to relative imports until protoc
	@# adds a --python_relative_imports flag or we switch to a package-aware plugin.
	@cd $(GENERATED_OUT) && for f in *_pb2.py; do \
		sed -i.bak 's/^import \(.*_pb2\) as/from . import \1 as/' "$$f" && rm -f "$$f.bak"; \
	done
	@touch $(GENERATED_OUT)/__init__.py
	@echo "Proto stubs generated in $(GENERATED_OUT)/"

# ---------------------------------------------------------------------------
# generate-all
# Runs all code-generation steps: UniFFI Python bindings and Python protobuf
# stubs. Proto is generated first to ensure the __init__.py marker exists
# before the UniFFI wrapper references the package.
# ---------------------------------------------------------------------------
generate-all: generate-proto generate-bindings generate-flows

# ---------------------------------------------------------------------------
# generate-flows
# Generates flow methods (authorize, capture, etc.) by running the SDK
# codegen script. Depends on install-codegen-deps so jinja2 etc. are available (CI and local).
# ---------------------------------------------------------------------------
generate-flows: install-codegen-deps
	@echo "Generating Python flow methods..."
	@python3 $(REPO_ROOT)/scripts/generators/code/generate.py --lang python
	@echo "Python flow methods generated."

# ---------------------------------------------------------------------------
# pack-archive
# Builds the SDK distribution wheel (.whl) using pip.
# Assumes generated/ already contains the UniFFI Python bindings, proto stubs,
# and the native FFI library. Does not rebuild any sources.
# ---------------------------------------------------------------------------
pack-archive:
	@mkdir -p $(PACKAGE_DIR)
	@# Only remove the transient pure wheel this build produces — NOT the
	@# per-platform wheels `dist` retags from it (those must survive the loop).
	@rm -f $(PACKAGE_DIR)/$(subst -,_,$(PACKAGE_NAME))-*-py3-none-any.whl
	@rm -rf $(SDK_ROOT)/build
ifdef VERSION
	@sed -i.bak 's/^version = .*/version = "$(VERSION)"/' $(SDK_ROOT)/pyproject.toml
endif
	@cd $(SDK_ROOT) && python3 -m pip wheel . --no-deps --wheel-dir $(PACKAGE_DIR)/
ifdef VERSION
	@mv $(SDK_ROOT)/pyproject.toml.bak $(SDK_ROOT)/pyproject.toml
endif
	@echo "Wheel built: $(WHEEL_FILE)"

# ---------------------------------------------------------------------------
# install
# Builds the SDK wheel. Python wheels do not require a system-level install
# step analogous to Maven local — users install directly from the .whl file.
# This target is a no-op beyond pack-archive and exists for interface parity
# with the other SDK Makefiles.
# ---------------------------------------------------------------------------
install: pack-archive

# ---------------------------------------------------------------------------
# test-package
# Full end-to-end local test: builds the FFI library, generates all code
# artifacts, packs the wheel, then installs it into an isolated temp directory
# and runs the smoke test to verify the package works correctly.
# The temp directory is cleaned up after the test.
# ---------------------------------------------------------------------------
test-package: generate-all pack-archive
	@echo "Testing packed wheel in isolation..."
	@rm -rf /tmp/test-hyperswitch-py
	@mkdir -p /tmp/test-hyperswitch-py
	@cp $(SDK_ROOT)/smoke-test/test_smoke.py /tmp/test-hyperswitch-py/
	@# Copy credentials file if it exists
	@if [ -f $(REPO_ROOT)/creds.json ]; then \
		cp $(REPO_ROOT)/creds.json /tmp/test-hyperswitch-py/; \
	else \
		echo "  Note: creds.json not found, test will use placeholder credentials"; \
	fi
	@python3 -m pip install \
		--target /tmp/test-hyperswitch-py \
		$(WHEEL_FILE) \
		--force-reinstall
	@cp $(REPO_ROOT)/sdk/generated/flows.json /tmp/test-hyperswitch-py/
	@cd /tmp/test-hyperswitch-py && python3 test_smoke.py --connectors $(CONNECTORS) --examples-dir $(REPO_ROOT)/examples
	@echo "Running composite flow test..."
	@cp $(SDK_ROOT)/smoke-test/test_smoke_composite.py /tmp/test-hyperswitch-py/
	@cd /tmp/test-hyperswitch-py && python3 test_smoke_composite.py --creds-file creds.json
	@echo "Running webhook smoke test..."
	@cp $(SDK_ROOT)/smoke-test/test_smoke_webhook.py /tmp/test-hyperswitch-py/
	@cd /tmp/test-hyperswitch-py && python3 test_smoke_webhook.py
	@rm -rf /tmp/test-hyperswitch-py
	@echo "Package test passed."

# ---------------------------------------------------------------------------
# test-package-mock
# Same as test-package but runs in MOCK mode (no real HTTP calls).
# Uses examples/connector/connector.py files and verifies req_transformer only.
# ---------------------------------------------------------------------------
test-package-mock: generate-all pack-archive
	@echo "Testing packed wheel in MOCK mode (no real HTTP)..."
	@rm -rf /tmp/test-hyperswitch-py-mock
	@mkdir -p /tmp/test-hyperswitch-py-mock
	@cp $(SDK_ROOT)/smoke-test/test_smoke.py /tmp/test-hyperswitch-py-mock/
	@# Copy mock credentials file
	@if [ -f $(REPO_ROOT)/creds_dummy.json ]; then \
		cp $(REPO_ROOT)/creds_dummy.json /tmp/test-hyperswitch-py-mock/creds.json; \
	else \
		echo "  Note: creds_dummy.json not found, test will use placeholder credentials"; \
	fi
	@python3 -m pip install \
		--target /tmp/test-hyperswitch-py-mock \
		$(WHEEL_FILE) \
		--force-reinstall
	@cp $(REPO_ROOT)/sdk/generated/flows.json /tmp/test-hyperswitch-py-mock/
	@# Copy examples to directory structure expected by smoke test
	@mkdir -p /tmp/test-hyperswitch-py-mock/examples/$(CONNECTORS)
	@cp $(REPO_ROOT)/examples/$(CONNECTORS)/$(CONNECTORS).py /tmp/test-hyperswitch-py-mock/examples/$(CONNECTORS)/
	@cd /tmp/test-hyperswitch-py-mock && python3 test_smoke.py --connectors $(CONNECTORS) --creds-file creds.json --examples-dir ./examples --mock
	@rm -rf /tmp/test-hyperswitch-py-mock
	@echo "Package mock test passed."

# ---------------------------------------------------------------------------
# test-composite
# Runs the composite flow smoke test (access token + authorize flow).
# Tests the PayPal access token composite flow in an isolated environment.
# ---------------------------------------------------------------------------
test-composite: generate-all pack-archive
	@echo "Testing composite flow in isolation..."
	@rm -rf /tmp/test-hyperswitch-py-composite
	@mkdir -p /tmp/test-hyperswitch-py-composite
	@cp $(SDK_ROOT)/smoke-test/test_smoke_composite.py /tmp/test-hyperswitch-py-composite/
	@# Copy credentials file if it exists
	@if [ -f $(REPO_ROOT)/creds.json ]; then \
		cp $(REPO_ROOT)/creds.json /tmp/test-hyperswitch-py-composite/; \
	fi
	@python3 -m pip install \
		--target /tmp/test-hyperswitch-py-composite \
		$(WHEEL_FILE) \
		--force-reinstall
	@cd /tmp/test-hyperswitch-py-composite && python3 test_smoke_composite.py --creds-file creds.json
	@rm -rf /tmp/test-hyperswitch-py-composite
	@echo "Composite flow test passed."

# ---------------------------------------------------------------------------
# test-grpc
# End-to-end gRPC smoke test: builds both FFI libraries, packs the wheel,
# installs it in an isolated temp directory, then runs test_smoke_grpc.py.
# ---------------------------------------------------------------------------
GRPC_PROFILE    ?= release-fast
GRPC_SERVER_BIN := $(REPO_ROOT)/target/$(PLATFORM)/$(GRPC_PROFILE)/grpc-server

# Run gRPC test assuming server is already running (used by top-level test-grpc)
test-grpc-no-server: build-ffi-lib build-grpc-ffi-lib generate-all pack-archive
	@echo "Testing gRPC flows in isolation..."
	@rm -rf /tmp/test-hyperswitch-py-grpc
	@mkdir -p /tmp/test-hyperswitch-py-grpc
	@python3 -m pip install \
		--target /tmp/test-hyperswitch-py-grpc \
		$(WHEEL_FILE) \
		--force-reinstall
	@cp -f $(GRPC_FFI_LIBRARY) /tmp/test-hyperswitch-py-grpc/payments/generated/
	@cp $(SDK_ROOT)/smoke-test/test_smoke_grpc.py /tmp/test-hyperswitch-py-grpc/
	@cp $(REPO_ROOT)/sdk/generated/flows.json /tmp/test-hyperswitch-py-grpc/
	@if [ -f $(REPO_ROOT)/creds.json ]; then \
		cp $(REPO_ROOT)/creds.json /tmp/test-hyperswitch-py-grpc/; \
	else \
		echo "  Note: no creds.json found, test will use placeholder credentials"; \
	fi
	@cd /tmp/test-hyperswitch-py-grpc && PYTHONPATH=/tmp/test-hyperswitch-py-grpc FORCE_COLOR=1 \
		python3 test_smoke_grpc.py \
		--connectors $(CONNECTORS) --examples-dir $(REPO_ROOT)/examples
	@rm -rf /tmp/test-hyperswitch-py-grpc

test-grpc: build-ffi-lib build-grpc-ffi-lib generate-all pack-archive
	@echo "Building grpc-server ($(GRPC_PROFILE))..."
	@cd $(REPO_ROOT) && cargo build -p grpc-server --profile $(GRPC_PROFILE) --target $(PLATFORM) 2>&1
	@echo "Starting gRPC server..."
	@pkill -KILL -f grpc-server 2>/dev/null || true
	@sleep 1
	@cd $(REPO_ROOT) && $(GRPC_SERVER_BIN) > /tmp/grpc-server-py.log 2>&1 &
	@sleep 2
	@echo "Testing gRPC flows in isolation..."
	@rm -rf /tmp/test-hyperswitch-py-grpc
	@mkdir -p /tmp/test-hyperswitch-py-grpc
	@python3 -m pip install \
		--target /tmp/test-hyperswitch-py-grpc \
		$(WHEEL_FILE) \
		--force-reinstall
	@cp -f $(GRPC_FFI_LIBRARY) /tmp/test-hyperswitch-py-grpc/payments/generated/
	@cp $(SDK_ROOT)/smoke-test/test_smoke_grpc.py /tmp/test-hyperswitch-py-grpc/
	@if [ -f $(REPO_ROOT)/creds.json ]; then \
		cp $(REPO_ROOT)/creds.json /tmp/test-hyperswitch-py-grpc/; \
	else \
		echo "  Note: no creds.json found, test will use placeholder credentials"; \
	fi
	@cd /tmp/test-hyperswitch-py-grpc && PYTHONPATH=/tmp/test-hyperswitch-py-grpc FORCE_COLOR=1 \
		python3 test_smoke_grpc.py \
		--connectors $(CONNECTORS) --examples-dir $(REPO_ROOT)/examples; \
		EXIT=$$?; \
		pkill -f grpc-server 2>/dev/null || true; \
		rm -rf /tmp/test-hyperswitch-py-grpc; \
		exit $$EXIT

# ---------------------------------------------------------------------------
# dist
# Builds the distribution wheel for all supported platforms.
# Copies pre-built native binaries for each target platform into the generated
# output directory, generates proto stubs, then packs the wheel. UniFFI Python
# bindings are expected to be already present (generated by a prior
# generate-bindings step or downloaded from a CI artifact).
# ---------------------------------------------------------------------------
# Supported platforms, one wheel per entry: <cargo-triple>:<pypi-platform-tag>.
# Each wheel bundles exactly ONE native lib and is tagged for that platform so
# pip installs the correct arch. Adding a platform here is a one-line change.
# manylinux_2_39 = glibc floor of the ubuntu-24.04 build host.
PY_PLATFORMS := \
  x86_64-unknown-linux-gnu:manylinux_2_39_x86_64 \
  aarch64-unknown-linux-gnu:manylinux_2_39_aarch64 \
  aarch64-apple-darwin:macosx_11_0_arm64

dist:
	@echo "Building per-platform Python wheels..."
	@mkdir -p $(GENERATED_OUT) $(PACKAGE_DIR)
	@python3 -m pip install --quiet wheel 2>/dev/null || true
	@# One wheel per platform, each carrying only that arch's native lib, tagged
	@# so pip selects the right one. Fail closed if a required binary is missing
	@# unless ALLOW_PARTIAL_DIST=1 (deliberate single-platform build; do NOT
	@# publish such a partial set). Missing one arch is how 0.3.0 went out broken.
	@rm -f $(PACKAGE_DIR)/$(subst -,_,$(PACKAGE_NAME))-*.whl
	@built=0; missing=0; \
	for entry in $(PY_PLATFORMS); do \
		triple=$${entry%%:*}; tag=$${entry##*:}; \
		ext=so; case "$$triple" in *apple-darwin) ext=dylib;; esac; \
		lib="$(REPO_ROOT)/target/$$triple/release/libconnector_service_ffi.$$ext"; \
		if [ ! -f "$$lib" ]; then echo "  missing $$triple: $$lib"; missing=1; continue; fi; \
		rm -f $(GENERATED_OUT)/libconnector_service_ffi.so $(GENERATED_OUT)/libconnector_service_ffi.dylib; \
		cp -f "$$lib" $(GENERATED_OUT)/; \
		$(MAKE) -s -C $(SDK_ROOT) pack-archive; \
		whl="$$(ls $(PACKAGE_DIR)/$(subst -,_,$(PACKAGE_NAME))-*-py3-none-any.whl)"; \
		python3 -m wheel tags --remove --python-tag py3 --abi-tag none --platform-tag "$$tag" "$$whl" >/dev/null; \
		echo "  built $$tag wheel"; \
		built=$$((built+1)); \
	done; \
	if [ "$$missing" = "1" ]; then \
		if [ "$(ALLOW_PARTIAL_DIST)" = "1" ]; then \
			echo "  WARNING: ALLOW_PARTIAL_DIST=1 — partial platform set; do NOT publish it."; \
		else \
			echo "ERROR: missing required platform binaries (see above)." >&2; \
			echo "       Build/stage the missing target(s), or set ALLOW_PARTIAL_DIST=1 for a deliberate single-platform build." >&2; \
			exit 1; \
		fi; \
	fi; \
	if [ "$$built" = "0" ]; then echo "ERROR: no wheels built." >&2; exit 1; fi
	@echo "Distribution wheels created in $(PACKAGE_DIR)/:"; ls -1 $(PACKAGE_DIR)/*.whl

# ---------------------------------------------------------------------------
# publish
# Publishes the package to PyPI.
# Requires TWINE_USERNAME and TWINE_PASSWORD to be set.
# ---------------------------------------------------------------------------
publish:
	@if [ -z "$(TWINE_USERNAME)" ] || [ -z "$(TWINE_PASSWORD)" ]; then \
		echo "Error: TWINE_USERNAME or TWINE_PASSWORD is not set"; \
		echo "Set them with:"; \
		echo "  export TWINE_USERNAME=__token__"; \
		echo "  export TWINE_PASSWORD=pypi-xxxxx"; \
		exit 1; \
	fi
	@# Publish the per-platform wheels exactly as built by `dist` — do NOT
	@# rebuild here. Rebuilding would repack from whatever binaries happen to be
	@# staged in this environment and can drop a platform, producing wheels
	@# different from the ones validated in dry-run.
	@if ! ls $(PACKAGE_DIR)/*.whl >/dev/null 2>&1; then \
		echo "Error: no wheels found in $(PACKAGE_DIR)"; \
		echo "Run 'make dist' first (it builds one wheel per platform)."; \
		exit 1; \
	fi
	@echo "Publishing hyperswitch-prism wheels to PyPI..."
	@python3 -m pip install twine --quiet
	@python3 -m twine upload $(PACKAGE_DIR)/*.whl
	@echo "Published hyperswitch-prism to PyPI."

# ---------------------------------------------------------------------------
# Pre-publish checks
# ---------------------------------------------------------------------------

# publish-check-auth
# Verifies that TWINE_USERNAME and TWINE_PASSWORD environment variables are set.
publish-check-auth:
	@if [ -z "$(TWINE_USERNAME)" ]; then \
		echo "Error: TWINE_USERNAME is not set"; \
		exit 1; \
	fi
	@if [ -z "$(TWINE_PASSWORD)" ]; then \
		echo "Error: TWINE_PASSWORD is not set"; \
		exit 1; \
	fi
	@echo "PyPI authentication credentials are configured."

# publish-check-version
# Checks if $(PACKAGE_VERSION) already exists on PyPI.
# Exits with error if version already exists (prevents accidental republish).
publish-check-version:
	@echo "Checking if hyperswitch-prism $(PACKAGE_VERSION) exists on PyPI..."
	@if curl -s https://pypi.org/pypi/hyperswitch-prism/json | \
		python3 -c "import sys, json; data=json.load(sys.stdin); versions=list(data.get('releases', {}).keys()); exit(0 if '$(PACKAGE_VERSION)' in versions else 1)" 2>/dev/null; then \
		echo "Error: Version $(PACKAGE_VERSION) already exists on PyPI"; \
		echo "Increment the version in pyproject.toml before publishing."; \
		exit 1; \
	fi
	@echo "Version $(PACKAGE_VERSION) does not exist on PyPI - OK to publish."

# publish-check-dry-run
# Validates the distribution package without publishing.
# Uses twine check to verify wheel metadata and lists wheel contents.
publish-check-dry-run:
	@# Validate the wheels exactly as built by `dist` — do NOT rebuild here, so
	@# the check covers the same artifacts that `publish` will upload.
	@if ! ls $(PACKAGE_DIR)/*.whl >/dev/null 2>&1; then \
		echo "Error: no wheels found in $(PACKAGE_DIR)"; \
		echo "Run 'make dist' first (it builds one wheel per platform)."; \
		exit 1; \
	fi
	@echo "Validating wheel packages..."
	@python3 -m pip install twine --quiet 2>/dev/null || true
	@python3 -m twine check $(PACKAGE_DIR)/*.whl
	@for whl in $(PACKAGE_DIR)/*.whl; do \
		echo "Contents of $$whl:"; \
		python3 -m zipfile -l "$$whl" | grep -E '\.(so|dylib)' || echo "  (no native lib!)"; \
	done
	@echo "Dry-run validation passed."

# publish-check
# Runs all pre-publish checks in sequence.
publish-check: publish-check-auth publish-check-version publish-check-dry-run
	@echo "All Python pre-publish checks passed."

clean:
	@rm -rf $(GENERATED_OUT)
	@rm -f $(SDK_ROOT)/src/payments/_generated_flows.py \
	        $(SDK_ROOT)/src/payments/connector_client.pyi
	@rm -rf $(SDK_ROOT)/build $(SDK_ROOT)/*.egg-info $(SDK_ROOT)/src/*.egg-info
