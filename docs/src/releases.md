# Releases

drust is released as Git tags: sites depend on a tag, as [Starting a site](sites.md) says. It is not
published on crates.io. Each tag also gets images on GHCR and a GitHub release with SBOMs, as
[The release workflow](#the-release-workflow) says.

## Versions

Versions follow [semantic versioning](https://semver.org). Before 1.0, a change that sites must
adapt to raises the middle number (0.2.0 to 0.3.0), and anything else the last (0.2.0 to 0.2.1).
These count as changes sites must adapt to:

- a change to a public Rust API that a module could use, such as the `Module` trait;
- a change to the props of a page, which breaks sites that replaced the page;
- a setting that is removed or now means something else;
- anything someone has to do by hand to upgrade.

New migrations and updates are not breaking on their own: `drust upgrade` applies them.

## Making a release

1. Make sure `scripts/check.sh` and `scripts/e2e.sh` pass on `main`.
2. Set `version` under `[workspace.package]` in `Cargo.toml`, and run `cargo check` so that
   `Cargo.lock` follows.
3. In `CHANGELOG.md`, turn "Unreleased" into the version and the date, written exactly as
   `## 0.3.0 - 2027-01-15` (the version, a hyphen with a space each side, and the date as
   year-month-day), and start a new "Unreleased" above it. The release notes are taken from that
   section.
4. Commit, then tag and push the tag:

   ```sh
   git tag -a v0.3.0 -m "drust 0.3.0"
   git push origin v0.3.0
   ```

5. Watch the Release workflow in the repository's Actions tab. When it is done, the release is on
   the repository's Releases page.

A tag never moves once it is pushed: sites have it in their `Cargo.lock`. Fix a mistake with the
next version.

## The release workflow

Pushing a tag that starts with `v` runs `.github/workflows/release.yml`. It:

1. Stops if the tag, without the `v`, is not the `version` in `Cargo.toml`. Nothing is pushed.
2. Builds the two images the `Dockerfile` makes, from scratch and for `linux/amd64`, and pushes
   them to GHCR, each tagged with the version and with the first 12 characters of the commit
   (which `drust --version` also shows):
   - `ghcr.io/cruno91/drust:0.3.0`, the program;
   - `ghcr.io/cruno91/drust-renderer:0.3.0`, the page renderer.
3. Makes an SBOM (a list of every package in it) in CycloneDX JSON for each image with
   [Syft](https://github.com/anchore/syft), one for the Rust crates in `Cargo.lock` with
   [cargo-cyclonedx](https://github.com/CycloneDX/cyclonedx-rust-cargo), and one for the npm
   packages in `frontend/package-lock.json` with Syft.
4. Attests each image's build provenance (which workflow built it, from which commit) and its SBOM.
   The attestations are signed with [Sigstore](https://www.sigstore.dev) for the workflow's
   identity, and kept on GitHub and next to the image on GHCR.
5. Makes a GitHub release for the tag, with the four SBOM files attached and the version's section
   of `CHANGELOG.md` as its notes. Without such a section, the notes link to `CHANGELOG.md`.

The image SBOMs list what is installed in the image: the Debian or Alpine packages, and Node.js
and npm in the renderer. They don't list the Rust crates compiled into `drust` or the npm packages
bundled into the JavaScript; the `cargo` and `npm` SBOMs list those.

### Verifying an image

With the [GitHub CLI](https://cli.github.com), check that an image was built by drust's release
workflow:

```sh
gh attestation verify oci://ghcr.io/cruno91/drust:0.3.0 --owner cruno91
```

It fails if the image was not built and signed by a workflow in a `cruno91` repository. Add
`--repo cruno91/drust` to accept only this one, and use a digest (`oci://ghcr.io/cruno91/drust@sha256:…`)
to check exactly the image you run.

To read an image's SBOM, take it from its attestation, which also verifies it:

```sh
gh attestation verify oci://ghcr.io/cruno91/drust:0.3.0 --owner cruno91 \
  --predicate-type https://cyclonedx.org/bom --format json \
  --jq '.[0].verificationResult.statement.predicate' > drust-sbom.cdx.json
```

or download the files from the release (`gh release download v0.3.0 --repo cruno91/drust --pattern '*.cdx.json'`).
Any CycloneDX tool reads them; for example, `grype sbom:drust-sbom.cdx.json` checks the packages
in it for known vulnerabilities.

### The packages on GHCR

GHCR may make a new package private, and the first release creates two (`drust` and
`drust-renderer`). After the first release, the owner of the repository checks each one:

1. On GitHub, open the profile menu, then **Your profile**, then the **Packages** tab, and open the
   package.
2. Under **Package settings**, in **Danger Zone**, choose **Change visibility**, then **Public**.
3. Back on the package's page, check that it names `cruno91/drust` as its repository. The
   workflow sets the `org.opencontainers.image.source` label, which links it; if it is missing,
   choose **Connect Repository** and pick `drust`.
4. Under **Package settings**, in **Manage Actions access**, check that `drust` has the **Write**
   role, so that the next release can push to it.

## The changelog

Each release has the parts that apply:

- **Added**, **Changed**, **Fixed**, **Removed**: what a site owner notices.
- **Upgrading**: what to do, in order. Include new migrations and updates and anything they take
  long on, settings that changed, the props of pages that changed, and `Module` methods that
  changed.
