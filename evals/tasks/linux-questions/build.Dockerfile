FROM debian:trixie-slim
RUN apt-get update && apt-get install -y --no-install-recommends \
    gcc make flex bison bc libelf-dev libssl-dev perl python3 cpio kmod xz-utils libdw-dev pahole ca-certificates \
 && rm -rf /var/lib/apt/lists/*
