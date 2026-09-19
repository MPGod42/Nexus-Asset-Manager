# Security Policy

## Supported versions

Security fixes are applied on the latest `main` branch.

## Reporting a vulnerability

Please **do not** open a public issue for security reports.

Use [GitHub Security Advisories](https://github.com/mpgod42/nexus-asset-manager/security/advisories/new) so the report stays private until a fix is ready.

Include:

- A description of the issue and impact
- Steps to reproduce, or a proof of concept
- Affected version / commit if you know it

## Scope notes

The app indexes local files, shells out to ffmpeg for some media, and can download GGUF vision models plus a llama.cpp Vulkan runtime. Treat those paths as trusted-local: do not point the library at untrusted archives or models unless you understand the risk.
