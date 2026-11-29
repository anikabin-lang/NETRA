# NETRA document-intelligence worker (Python, PaddleOCR). Build context: repository root.
# OCR models are NOT in the image or in Git: they are staged at startup from a read-only private bucket mount
# into the in-memory cache and verified against deploy/cloudrun/models/paddleocr.sha256.
FROM python:3.12-slim-bookworm
RUN apt-get update && apt-get install -y --no-install-recommends libgomp1 && rm -rf /var/lib/apt/lists/* \
    && useradd --create-home --uid 10001 netra
WORKDIR /app
COPY ml/doc/requirements.txt ./
RUN pip install --no-cache-dir -r requirements.txt
# paddlex pulls opencv-contrib-python (GUI build, needs libGL). Re-install the pinned headless build last so `cv2`
# resolves to it, exactly as in the tested local environment (cv2 5.1.0 headless). Fails the build if it does not.
RUN pip install --no-cache-dir --no-deps --force-reinstall opencv-python-headless==5.1.0.95 \
    && python -c "import cv2; assert cv2.__version__.startswith('5.1'), cv2.__version__"
COPY ml/doc/netra_doc ./netra_doc
COPY deploy/cloudrun/models/paddleocr.sha256 /app/paddleocr.sha256
ENV PYTHONUNBUFFERED=1 \
    PYTHONDONTWRITEBYTECODE=1 \
    NETRA_DOC_WORKER_PORT=8789 \
    PADDLE_PDX_CACHE_HOME=/tmp/paddle-models \
    PADDLE_PDX_DISABLE_MODEL_SOURCE_CHECK=True \
    NETRA_DOC_MODEL_SOURCE=/models/paddleocr/3.7.0 \
    NETRA_DOC_MODEL_SHA256SUMS=/app/paddleocr.sha256 \
    OMP_NUM_THREADS=2
USER netra
CMD ["python", "-m", "netra_doc.server"]
