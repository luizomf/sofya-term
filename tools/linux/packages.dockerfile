# Where packages.sh makes the packages: the oldest release that they're for, with what the build takes.
FROM ubuntu:22.04
RUN apt-get update && apt-get install -y --no-install-recommends \
  ca-certificates curl dpkg-dev file gcc git libpango1.0-dev rpm xz-utils && rm -rf /var/lib/apt/lists
# What comes from outside is what it was when it was chosen. A new version brings its sums, one for each processor.
RUN case $(uname -m) in \
    x86_64) sum=1cbe9df9f27e6b78d14ccbca43b6703a404ef79ef1c463de901d7f088d4e2026 ;; \
    aarch64) sum=9e8d11661d4ae3bd57702a3832781e23ad151dde5798e16a5ccd503f65234ff8 ;; \
  esac && \
  curl -sSfLo /tmp/zig "https://ziglang.org/download/0.17.0/zig-$(uname -m)-linux-0.17.0.tar.xz" && \
  echo "$sum /tmp/zig" | sha256sum --check --quiet && \
  mkdir /usr/local/zig && tar -xJf /tmp/zig --strip-components=1 -C /usr/local/zig && rm /tmp/zig
RUN case $(uname -m) in \
    x86_64) sum=3ad1e94ea1e63d69d1961f4fb15ccbbe9575d906111f96d2cb4dce6df48f71b4 ;; \
    aarch64) sum=eb4d9ff6ebd2518152a8308729431a04b3836e71d2bd5ead7aea69f91a71162e ;; \
  esac && \
  about=cargo-about-0.9.3-$(uname -m)-unknown-linux-musl && \
  curl -sSfLo /tmp/about "https://github.com/EmbarkStudios/cargo-about/releases/download/0.9.3/$about.tar.gz" && \
  echo "$sum /tmp/about" | sha256sum --check --quiet && \
  tar -xzf /tmp/about --strip-components=1 -C /usr/local/bin "$about/cargo-about" && rm /tmp/about
ENV PATH=/usr/local/cargo/bin:/usr/local/zig:$PATH RUSTUP_HOME=/usr/local/rustup
COPY rust-toolchain.toml /
# The first cargo that runs beside that file brings the version that it asks for.
RUN curl -sSf https://sh.rustup.rs | CARGO_HOME=/usr/local/cargo sh -s -- -y --profile minimal --default-toolchain none && cargo --version
