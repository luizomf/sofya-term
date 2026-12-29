# Where debian.sh makes the .deb: the oldest release that it's for, with what the build takes.
FROM ubuntu:22.04
RUN apt-get update && apt-get install -y --no-install-recommends \
  ca-certificates curl dpkg-dev gcc git libpango1.0-dev xz-utils && rm -rf /var/lib/apt/lists
RUN mkdir /usr/local/zig && curl -sSfL "https://ziglang.org/download/0.17.0/zig-$(uname -m)-linux-0.17.0.tar.xz" | \
  tar -xJ --strip-components=1 -C /usr/local/zig
RUN about=cargo-about-0.9.3-$(uname -m)-unknown-linux-musl && \
  curl -sSfL "https://github.com/EmbarkStudios/cargo-about/releases/download/0.9.3/$about.tar.gz" | \
  tar -xz --strip-components=1 -C /usr/local/bin "$about/cargo-about"
ENV PATH=/usr/local/cargo/bin:/usr/local/zig:$PATH RUSTUP_HOME=/usr/local/rustup
COPY rust-toolchain.toml /
# The first cargo that runs beside that file brings the version that it asks for.
RUN curl -sSf https://sh.rustup.rs | CARGO_HOME=/usr/local/cargo sh -s -- -y --profile minimal --default-toolchain none && cargo --version
