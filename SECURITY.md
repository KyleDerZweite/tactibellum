# Security Policy

## Scope

Tactibellum processes `.grbr` replay files and local `Player.log` files on the user's device. Replay parsing rejects files over 8 MiB, invalid UTF-8, DTDs, and XML entity declarations.

## Reporting a vulnerability

Please do not post exploit details or reproduction payloads in a public issue.

- Email [security@kylehub.dev](mailto:security@kylehub.dev) directly, or submit a private advisory via the repository's **Security** tab (when GitHub Private Vulnerability Reporting is enabled).
- Include a description of the issue, reproduction steps (an anonymized replay or minimal test case if applicable), and potential impact.
