# Security policy

## Supported versions

Fino has not had a public release. Security fixes land on `main`. After 0.1.0, fixes will go to the latest released version.

## Report a vulnerability

Do not open a public issue for a vulnerability.

Use GitHub's private reporting: open the repository's **Security** tab and choose **Report a vulnerability**. Include the Fino commit or version, the platform, a minimal script or command that shows the problem, and what an attacker gains.

You should get a first reply within seven days. Please allow time for a fix before publishing details.

## Scope

In scope:

- The `fino` runner and its standard library, including filesystem, process, HTTP, TCP, SQLite and MCP providers.
- Sandbox or capability checks that a script can bypass, such as a provider that performs an operation the host did not grant.
- Standalone executables produced by `fino build`.

Out of scope:

- A script that does what its author wrote. Fino runs scripts with the user's own permissions and is not a sandbox. A host that supplies restricted providers limits which capabilities a script is granted. It does not isolate the VM or bound its memory and CPU use, so untrusted code still needs an isolation backend. [Execution providers](docs/execution-providers.md)
- Vulnerabilities in third-party agent CLIs that Fino examples launch.
