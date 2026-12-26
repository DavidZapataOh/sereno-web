locals {
  # On RDS, pg_partman maintenance is scheduled with pg_cron; pg_partman_bgw is not an allowed preload library.
  # https://docs.aws.amazon.com/AmazonRDS/latest/UserGuide/PostgreSQL_Partitions.html
  db_params = {
    "shared_preload_libraries" = "pg_cron,pg_stat_statements"
    "cron.database_name"       = "smoke"
    "rds.force_ssl"            = "1"
  }
  # RDS rejects apply_method "immediate" for static parameters.
  db_static_params = ["shared_preload_libraries", "cron.database_name"]
}

# Always present (no cost) so the host group can name it; no inline rules, so Terraform removes the default egress.
resource "aws_security_group" "db" {
  name        = "smoke-db"
  description = "PostgreSQL: ingress 5432 from the host only, no egress."
  vpc_id      = aws_vpc.this.id

  tags = {
    Name = "smoke-db"
  }
}

# A separate rule: inline rules on both groups would reference each other in a cycle.
resource "aws_vpc_security_group_ingress_rule" "db_from_host" {
  count = var.enable_postgres ? 1 : 0

  security_group_id            = aws_security_group.db.id
  description                  = "PostgreSQL from the host"
  ip_protocol                  = "tcp"
  from_port                    = 5432
  to_port                      = 5432
  referenced_security_group_id = aws_security_group.host.id

  tags = {
    Name = "smoke-db-from-host"
  }
}

resource "aws_db_subnet_group" "smoke" {
  count = var.enable_postgres ? 1 : 0

  name       = "smoke"
  subnet_ids = [for s in aws_subnet.db : s.id]

  tags = {
    Name = "smoke"
  }
}

resource "aws_db_parameter_group" "smoke" {
  count = var.enable_postgres ? 1 : 0

  name   = "smoke-postgres18"
  family = "postgres18"

  dynamic "parameter" {
    for_each = local.db_params

    content {
      name         = parameter.key
      value        = parameter.value
      apply_method = contains(local.db_static_params, parameter.key) ? "pending-reboot" : "immediate"
    }
  }

  tags = {
    Name = "smoke-postgres18"
  }
}

# Launch shape: single-AZ db.t4g.micro next to the host. The master password lives only in Secrets Manager.
resource "aws_db_instance" "smoke" {
  count = var.enable_postgres ? 1 : 0

  identifier     = "smoke"
  engine         = "postgres"
  engine_version = "18.6"
  instance_class = "db.t4g.micro"
  db_name        = "smoke"
  username       = "postgres"

  manage_master_user_password         = true
  iam_database_authentication_enabled = true

  multi_az               = false
  availability_zone      = local.host_az
  db_subnet_group_name   = aws_db_subnet_group.smoke[0].name
  vpc_security_group_ids = [aws_security_group.db.id]
  parameter_group_name   = aws_db_parameter_group.smoke[0].name
  publicly_accessible    = false

  allocated_storage = 20
  storage_type      = "gp3"
  storage_encrypted = true

  backup_retention_period  = 1
  skip_final_snapshot      = true
  delete_automated_backups = true
  apply_immediately        = true

  tags = {
    Name = "smoke"
  }
}
