# Check formatting
fmt:
    cargo fmt --check

# Format code in place
fmt-fix:
    cargo fmt

# Lint with clippy pedantic
clippy:
    cargo clippy --all-targets -- -D warnings -W clippy::pedantic

# Run tests
test:
    cargo test

# Run all CI checks (fmt → clippy → test)
ci: fmt clippy test

# Build release binary
build:
    cargo build --release
