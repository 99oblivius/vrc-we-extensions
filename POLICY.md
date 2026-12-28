# Listing policy

## What can be listed

- The maintainer can read and build its source.
- Its author is named, and has the rights to publish it.
- Its license allows it to be distributed from here.
- Its manifest declares where it connects, and its `Cargo.toml` declares the disclosures a user should read before installing it (`[package.metadata.vrc-we] disclosures`).
- If its users must accept terms (the author's or a service's), it links to them with `terms` in the manifest, so the client can show them before installing.
- If those terms or a service it uses require a certain age, its terms say so.
- If it sends data about someone off the device, its README says what is sent, to whom and why, and links to that recipient's privacy notice.
- Its author can be reached privately about vulnerabilities.

An extension that needs its own service, its own repository or a paid account can be listed too, as long as the listing says so. The author is responsible for that service.

## What can't be listed

- Malware, or anything that hides what it does.
- An extension made to harm, harass, deceive or defame anyone, or to publish unlawful content.
- An extension that collects data about someone without them knowing.
- Adult content, or an extension presented as adult.
- An extension that claims to be part of vrc-WiredExpressions, or made or endorsed by its author, when it isn't.

## What listing means

The maintainer reads an extension before listing it, and checks it against this policy. That is not a warranty that the extension is safe, lawful where you live, or fit for any purpose, and it is not an endorsement by the maintainer or by the client's author.

Each extension is a separate product, manufactured by its author. Its defects, its handling of your data and the terms you accept are the author's responsibility. The maintainer is the author of the extensions they wrote.

Extensions are not part of the client. The client downloads one when you choose to install it.

## What gets removed

- An extension that does something its manifest, its disclosures or this policy doesn't declare.
- One that becomes something this policy doesn't allow.
- One that ships code its listed source doesn't build.
- One whose author asks people to run it outside these terms.
- One whose author wants it removed, or that the maintainer can't keep listing.

Removing an extension only takes it off the list. If you already installed it, it stays installed.

## Reports

Report a problem with an extension in this repository's issues, and a vulnerability privately ([SECURITY.md](SECURITY.md)). The maintainer reads them and applies this policy.

Installed extensions aren't monitored. What protects you is the client's sandbox and the permissions you approved.
