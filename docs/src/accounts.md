# People and accounts

## Registration and profile fields

Under **People → Account settings** you choose:

- whether visitors can register,
- whether an administrator has to approve them first,
- which profile fields people can fill in,
- which roles must use [two-factor login](two-factor-and-sso.md).

New accounts confirm their email address by link. People can reset a forgotten password by email
and are told when their password changes. This needs [email](email.md) to be set up.

### Changing profile fields

Once a profile field has been saved, its ID and type are fixed, because people's answers depend on
them. Removing a field deletes everyone's answers to it. The form asks you to confirm, and an
import tells you how many answers it would delete.

## The people list

The people list can be searched and is paged. Click a name to:

- see the person's profile fields (read only). This needs both "Manage users" and "See the profile
  fields of people on their page".
- delete the account.

## Deleting an account

Each time you delete an account, you choose what happens to the content it owns:

- **keep it**, without an owner, or
- **delete it** along with the account.

Media the person uploaded always stays. Their sessions, API tokens, pending links and queued emails
are deleted. The audit log keeps a record of the deletion with the account's number. The last
administrator can't be deleted.

### Letting people close their own accounts

Give a role the "Close your own account" permission and its members can close their accounts
themselves by entering their password. Their content stays. No role has this permission by default.
