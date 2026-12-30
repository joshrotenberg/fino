# The system that the Linux archive is built on. Its age decides which systems
# can run the archive: a build here needs glibc 2.34, one on Ubuntu 24.04 needs
# 2.38. The archive contains parts of this compiler's libraries, so the notices
# name its version. See release/notice-draft/native-evidence.md.
FROM ubuntu:22.04@sha256:f8094bc50f643efc04935a4bc01e4050c7e117cfaefc6653c8215aa876f7762f
RUN apt-get update \
    && apt-get install --yes --no-install-recommends gcc g++ libc6-dev \
    && rm -rf /var/lib/apt/lists/*
