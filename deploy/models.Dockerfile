FROM docker.io/library/python:3.12-slim-bookworm@sha256:44cf1793efa7c7a476bb0f2cff81443f4a072c90c1cb127e2924933daa3e8c64
RUN --network=none test -x /usr/bin/setpriv && \
    install -d -m 0700 -o 10001 -g 10001 /models /model-ipc
WORKDIR /app
COPY scripts/ scripts/
COPY models/catalog/ models/catalog/
USER 10001:10001
ENTRYPOINT ["python3", "-B", "-E", "-S", "-m", "scripts.serve_packaged_models"]
