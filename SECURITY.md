# Security policy

## Reporting a vulnerability

Please report security problems privately, through GitHub's private vulnerability reporting:
open the repository's **Security** tab and choose **Report a vulnerability**
([direct link](https://github.com/cruno91/drust/security/advisories/new)). Only the maintainers
can see the report. Please don't open a public issue or pull request for a vulnerability.

Include as much of this as you can:

- what the problem is, and what an attacker could do with it;
- the version or commit, and the setup it needs (settings, modules, a reverse proxy);
- the steps to reproduce it, or a proof of concept;
- any idea you have of how to fix it.

## What to expect

- We acknowledge the report within 5 working days.
- We tell you whether we accept it, and how serious we think it is, within 14 days.
- We work on a fix in a private advisory, and can add you to it to check the fix.
- We agree a disclosure date with you. Usually it is when a fixed release is out, and no later
  than 90 days after the report unless we agree otherwise.
- We credit you in the advisory and the changelog, by the name you choose, unless you would rather
  not be named.

## Supported versions

Fixes go into `main` and into the latest release. Older releases don't get fixes: upgrade to the
latest one. Until the first release is tagged, only `main` is supported.

## Scope

In scope: the code in this repository, which is drust's crates, its frontend, the `template/`
folder that sites start from, the `Dockerfile` and `deploy/`.

Out of scope:

- modules, themes, pages and settings that a site adds itself, and how a site is hosted and run;
- problems that need someone to already be an administrator, or to control the server or its
  settings;
- known problems in a dependency with no way to reach them from drust (please report those to the
  dependency);
- missing hardening with no attack that uses it, findings of automated scanners that nobody has
  checked, and denial of service by sheer volume of traffic.

`crates/auth/tests/common/test_rsa.pem` is a private key on purpose: the tests' pretend sign-in
provider signs its tokens with it. Nothing trusts it, so it is not a leaked secret.

See [Security](docs/src/security.md) for how drust is built and checked.
