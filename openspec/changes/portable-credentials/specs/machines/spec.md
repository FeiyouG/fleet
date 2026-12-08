## MODIFIED Requirements

### Requirement: Secrets via the provider
Machine profiles SHALL name secrets only, never values. The default, provider-neutral path is
`credentials` (and `api_key`), specified in the `credentials` capability: fleet reads each value
on the computer it runs on and delivers it through the machine interface. Proxy secrets
(`secrets`) SHALL still be delivered by the provider's egress proxy, for a token the agent must
never see; file secrets (`files`) by the provider's direct-secret files, and `fleet creds sync`
SHALL push laptop OAuth logins to them with refresh tokens removed. A listed credential MUST
NOT export a variable that is also a proxy secret, nor write a file that is also a file
secret, of the same profile.

#### Scenario: Git push with a proxied token
- **WHEN** an agent on a cloud machine pushes to GitLab with `GITLAB_TOKEN` granted
- **THEN** the push succeeds and the machine's environment holds only a placeholder

#### Scenario: Credentials and a proxy secret side by side
- **WHEN** a profile lists `credentials = { "gitlab" }` (exporting `GITLAB_TOKEN`) and `secrets = { "ANTHROPIC_API_KEY" }`
- **THEN** the machine gets the pushed GitLab token and only a placeholder for the Anthropic key
