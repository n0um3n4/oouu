# Security policy for the proposed project

No production release or security response contact exists yet. Establish a private maintainer reporting channel before public distribution. Do not publish a reproduction containing private spreadsheets, credentials, or live recipient addresses.

The security design is in [SECURITY_AND_PRIVACY.md](docs/engineering/SECURITY_AND_PRIVACY.md), with permissions and effect protocols in [PROTOCOLS.md](docs/PROTOCOLS.md). Security tests and release blockers are in [TEST_STRATEGY.md](docs/engineering/TEST_STRATEGY.md).

This blueprint has not undergone a penetration test or independent product security audit. Its small specification tests do not prove a production sandbox or authorization system. Default product intent is local-only inference, no off-device egress in strict-offline mode, narrow file grants, isolated first-party tools, authenticated local UI, and content-bound external effects. Any later remote API, plugin marketplace, arbitrary code execution, or multi-user deployment needs a separate threat model and release decision.
