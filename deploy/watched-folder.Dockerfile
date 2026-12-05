FROM docker.io/library/python:3.12-slim-bookworm@sha256:44cf1793efa7c7a476bb0f2cff81443f4a072c90c1cb127e2924933daa3e8c64
RUN install -d -m 0700 -o 10001 -g 10001 /folder-ipc
WORKDIR /app
COPY scripts/serve_watched_folder.py /app/
USER 10001:10001
ENTRYPOINT ["python3", "-I", "-B", "/app/serve_watched_folder.py"]
