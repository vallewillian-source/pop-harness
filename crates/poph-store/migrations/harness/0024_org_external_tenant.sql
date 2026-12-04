ALTER TABLE orgs ADD COLUMN external_tenant_id TEXT;

CREATE UNIQUE INDEX ux_orgs_external_tenant_id ON orgs (external_tenant_id);
