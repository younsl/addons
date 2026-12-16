# Metrics

`/metrics` on the HTTP port (default 8080) serves these metrics in the OpenMetrics text format. The chart's `serviceMonitor` scrapes it.

| Metric | Labels |
| --- | --- |
| `ghes_site_admin_operator_reconcile_total` | `kind`, `result` |
| `ghes_site_admin_operator_reconcile_duration_seconds` | `kind` |
| `ghes_site_admin_operator_membership_changes_total` | `resource`, `action` |
| `ghes_site_admin_operator_github_requests_total` | `method`, `code` |
| `ghes_site_admin_operator_mirror_changes_total` | `action` (`create_repository`, `create`, `update`, `delete`) |
| `ghes_site_admin_operator_gitlab_requests_total` | `method`, `code` |
| `ghes_site_admin_operator_actions_sync_changes_total` | `action` (`create_organization`, `create_repository`, `update_ref`) |
| `ghes_site_admin_operator_build_info` | `version`, `revision`, `rust_version`, `arch` |

## Conclusion

`reconcile_total` by `result` shows failing passes, and the two `requests_total` counters by `code` show which API is failing.
