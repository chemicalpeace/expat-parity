.PHONY: test lint miri staticlib clean

test:
	cargo test --locked --workspace --all-features
	cargo test --locked -p expat
	cargo test --locked -p expat --no-default-features
	scripts/staticlib-check.sh
	scripts/capi-check.sh
	if [ "$$(uname -s)" = Linux ]; then scripts/runtests-check.sh && scripts/w3c-check.sh; fi

lint:
	cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
	RUSTDOCFLAGS="-D warnings" cargo doc --locked --workspace --no-deps --all-features
	RUSTDOCFLAGS="-D warnings" cargo doc --locked -p expat --no-deps
	scripts/debt-check.sh
	scripts/verify-vendor.sh
	python3 scripts/gen_tables.py --check

miri:
	MIRIFLAGS=-Zmiri-strict-provenance cargo miri test --locked -p expat-capi
	MIRIFLAGS=-Zmiri-strict-provenance cargo miri test --locked -p expat --all-features

staticlib:
	scripts/build-staticlib.sh $(TARGET)

clean:
	@if test -L ./target || { test -e ./target && ! test -d ./target; }; then \
	  printf '%s\n' 'make clean: ./target must be a local build directory' >&2; exit 1; \
	fi
	rm -rf -- ./target
