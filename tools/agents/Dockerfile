# What every agent needs around it: Node for those that npm brings, a shell that marks its commands, a user that isn't
# root, and what wall.py makes its rules with. Each agent is one more layer, which try.py adds with its version.
FROM node:24-trixie-slim
RUN apt-get -qq update \
  && apt-get -qq install -y --no-install-recommends ca-certificates curl git iproute2 nftables procps python3 ripgrep zsh > /dev/null \
  && rm -rf /var/lib/apt/lists/* \
  && useradd -m -s /bin/zsh me \
  && install -d -o me /lab
# The programs of Sofya come at each run, in a volume, so that a new build needs no new image.
RUN ln -s /target/release/sofya-cli /usr/local/bin/sofya && ln -s /target/release/sofya-server /usr/local/bin/sofya-server
