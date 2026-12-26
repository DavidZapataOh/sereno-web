# Same extensions as the RDS instance (ADR 0003); the PGDG repository is already configured in the base image.
FROM postgres:18@sha256:2ea8630df176ad090ec92136dee850397c5af8781e4bcf2e4162593691c61bbc

RUN apt-get update \
  && apt-get install --no-install-recommends -y postgresql-18-pgvector postgresql-18-partman postgresql-18-cron \
  && rm -rf /var/lib/apt/lists/*
