# Backups and upgrades

## What to back up

Everything lives in two places, **the database** and **the uploads**. Also keep `SECRET_KEY` and
`deploy/.env` somewhere safe: without the key, encrypted secrets can't be read.

These commands use the `site` alias from [Deploying](production.md).

### The database

Make a copy every night:

```sh
site exec -T db pg_dump -U rustpal -Fc rustpal > rustpal-$(date +%F).dump
```

To restore into an empty database:

```sh
site exec -T db pg_restore -U rustpal -d rustpal --clean --if-exists < rustpal-2026-12-28.dump
```

### Uploads

On the `media` volume:

```sh
docker run --rm -v deploy_media:/media -v "$PWD:/backup" alpine tar czf /backup/media.tgz -C /media .
```

The volume's name starts with the name of the folder that holds the compose file. In S3, use the
bucket's own versioning or copies.

> **Test your restores.** Restore onto another machine now and then. A backup that has never been
> restored is only a guess.

## Upgrading

```sh
git pull
site up -d --build
```

Rustpal migrates the database every time it starts, all in one go before it accepts requests.

- **Take a backup first.** Migrations aren't undone if you go back to older code.
- **Rebuild the renderer along with the program**, because they share the pages (`--build` does
  both).
- The log page and the status page show whether the start went well.
