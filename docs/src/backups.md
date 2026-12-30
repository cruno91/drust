# Backups and upgrades

## What to back up

Everything lives in two places, **the database** and **the uploads**. Also keep `SECRET_KEY` and
`deploy/.env` somewhere safe: without the key, encrypted secrets can't be read.

These commands use the `site` alias from [Deploying](production.md).

### The database

Make a copy every night:

```sh
site exec -T db pg_dump -U drust -Fc drust > drust-$(date +%F).dump
```

To restore into an empty database:

```sh
site exec -T db pg_restore -U drust -d drust --clean --if-exists < drust-2026-12-28.dump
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

**Take a backup first.** Nothing an upgrade does is undone if you go back to older code: to go
back, restore the backup.

For a site made from the template, change the tag of drust first, as
[Starting a site](sites.md#updating-drust) says. For drust on its own:

```sh
git pull
site up -d --build
```

Read the "Upgrading" part of `CHANGELOG.md` for every release in between. The server upgrades the database when it starts, before it accepts requests. Rebuild the renderer
along with the program, because they share the pages (`--build` does both).

### What an upgrade does

`drust upgrade` does the same, and more, from the command line:

```sh
site run --rm drust upgrade --dry-run     # what it would do
site run --rm drust upgrade               # do it
site run --rm drust upgrade --config /config   # and import the setup, as `drust import` does
```

In order:

1. drust's own migrations.
2. The SQL of each module, then installing modules that are new to the site.
3. The updates of each module: Rust code that runs once.
4. With `--config FOLDER` (or `CONFIG_DIR`), the setup import. It makes the site match the files
   exactly, so check `--dry-run` first. See [Moving a site's setup](config-export.md).
5. The updates that need the imported setup.
6. Emptying every cache, on every server.

The server, when it starts, does all but step 4. It never imports the setup, because importing
deletes what the files don't have.

Only one upgrade runs at a time. If several servers start together, the others wait and then find
nothing left to do. With `AUTO_UPGRADE=off`, the server refuses to start until `drust upgrade` has
run, for setups where that is a step of its own.

### Other commands

| Command | What it does |
|---|---|
| `drust updates` | Lists what an upgrade would do, without doing it. |
| `drust cache-clear` | Empties every cache on every server. |
| `drust upgrade --forget MODULE` | Forgets a module that was taken out of the program. Its tables stay in the database. |

`export`, `import` and `reset-two-factor` refuse to run while the database needs an upgrade. The
status page shows it too, under "Database updates".

### When an upgrade refuses

| Message | What to do |
|---|---|
| a migration or update "that this program does not know" | Older code is running against a database a newer version upgraded. Run the newer code, or restore the backup from before that upgrade. |
| "was changed after it ran" | Someone edited a SQL file that already ran. Put it back and add a new file instead. |
| "is installed but is not in the program" | A module was removed from the site's `main.rs`. Put it back, or forget it with `--forget`. |

If a step fails, the steps before it stay done. Fix the cause and run `drust upgrade` again: it
carries on from where it stopped. The `upgrades` table keeps a history of every upgrade and its
steps.
