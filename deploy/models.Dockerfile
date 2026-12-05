FROM docker.io/library/python:3.12-slim-trixie@sha256:5b5fe805d367f8f5a359ded6ab2652b7f9a206453ee6ee789c0045ba6ec15016
RUN apt-get update \
    && apt-get install -y --no-install-recommends --only-upgrade libzstd1=1.5.7+dfsg-1+deb13u1 \
        libssl3t64=3.5.10-1~deb13u1 openssl-provider-legacy=3.5.10-1~deb13u1 openssl=3.5.10-1~deb13u1 \
    && rm -rf /var/lib/apt/lists/*
RUN --network=none test -x /usr/bin/setpriv && \
    install -d -m 0700 -o 10001 -g 10001 /models /model-ipc
WORKDIR /app
COPY scripts/ scripts/
COPY models/catalog/ models/catalog/
USER 10001:10001
ENTRYPOINT ["python3", "-B", "-E", "-S", "-m", "scripts.serve_packaged_models"]
