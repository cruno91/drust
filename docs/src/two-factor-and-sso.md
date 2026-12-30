# Two-factor login and single sign-on

> **Requires `SECRET_KEY`.** Both features store secrets the site has to read again (authenticator
> codes and the client secrets of providers), so they're encrypted with `SECRET_KEY` (see
> [Configuration](configuration.md)). Without it, the status page warns and these features stay off.

## Two-factor login

People set up an authenticator app on their account page, under **Two-factor login**.

- They get ten recovery codes. Each works once, and they're shown only once (only hashes are kept).
- At login, the password is checked first, then the code. Only then does a session start.
- Code attempts are rate-limited, just like password attempts.
- A password reset does not skip the code.
- API tokens aren't affected: they're separate credentials that people can limit and delete
  themselves.

### Requiring it

Under **People → Account settings**, choose roles that must use two-factor login. People with those
roles are sent to set it up and can't do anything else until they have.

### Removing someone's second step

If someone loses their device, an administrator can remove their second step from **People**, which
is recorded in the audit log, or from the command line:

```sh
rustpal reset-two-factor NAME
```

They then set it up again. If you ever lose `SECRET_KEY`, nobody's authenticator app works any
more, and you'll have to do this for everyone.

## Single sign-on

Under **People → Single sign-on**, add OpenID Connect providers such as Google, Microsoft Entra ID,
Okta or Keycloak. You need the provider's address, the client ID and the client secret. Register the
redirect address the page shows (`SITE_URL/user/sso/<id>/callback`) with the provider.

SAML is not supported.

### How people are matched to accounts

- People are matched by their identity at the provider.
- People can always link a provider themselves, from their account page while logged in.
- **Email linking is off by default.** Each provider has a checkbox that lets a first-time sign-in
  use an existing account with the same email address. It only applies if the provider says the
  address is verified and the account is active and confirmed. Accounts with two-factor login, or
  with any role beyond the default "authenticated" one, are never linked by email: only their
  owner can link them, while logged in.
- Someone without an account gets one only if registration is open (approval applies too), and only
  with a verified email address.

### Other details

- Every failure shows the same page, so nobody can find out which accounts exist.
- People who sign in through a provider aren't asked for a Rustpal code: the provider's own second
  step applies instead.
- Providers are not included in a [setup export](config-export.md).
