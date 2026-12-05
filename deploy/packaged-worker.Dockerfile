FROM docker.io/library/python:3.12-slim-bookworm@sha256:44cf1793efa7c7a476bb0f2cff81443f4a072c90c1cb127e2924933daa3e8c64
RUN install -d -m 0700 -o 10001 -g 10001 /ipc
WORKDIR /app
COPY scripts/demo.py scripts/serve_packaged_sales.py scripts/forward_packaged_browser.py /app/scripts/
COPY tools/__init__.py tools/spec_harness.py tools/sales_table.py tools/sales_csv.py \
     tools/sales_mapping.py tools/sales-header-evidence-v1.json \
     tools/sales_preview.py tools/sales_source.py tools/sales_xlsx.py \
     tools/xlsx_package.py tools/xlsx_sheet.py /app/tools/
USER 10001:10001
ENTRYPOINT ["python3", "-I", "-B", "/app/scripts/serve_packaged_sales.py"]
