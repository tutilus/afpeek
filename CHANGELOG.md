# Changelog

## [1.1.0](https://github.com/tutilus/afpeek/compare/v1.0.0...v1.1.0) (2026-12-17)


### Features

* Add records, triplets and repeating groups ([0666ce9](https://github.com/tutilus/afpeek/commit/0666ce9eca99ca09cae0352a83c1cd1bf1374b01))
* Decode every registered structured field and triplet ([0294463](https://github.com/tutilus/afpeek/commit/0294463a3102eabaac11e2d6031fca022cf842ab))
* Decode form maps and medium maps, hide the hex view's boxes ([b2240fc](https://github.com/tutilus/afpeek/commit/b2240fc77ed1c9608dee15ef968547ace36a9abd))
* Edit fields by type and bytes in hex, restore one record ([df36100](https://github.com/tutilus/afpeek/commit/df3610042ea15e7b15ab847f4ad7ffbf8584d8fb))
* Edit PTX text and delete records, saved to a new file ([8a3bca0](https://github.com/tutilus/afpeek/commit/8a3bca0ae0861dda5564d1be0aa6d4e676e39fb3))
* Extract pages, resources, embedded objects and text ([cde8d4e](https://github.com/tutilus/afpeek/commit/cde8d4ea3d95f3c19c2614ab340f555c99400133))
* Show record contents, search text as shown and complete sf: types ([b07b70a](https://github.com/tutilus/afpeek/commit/b07b70acdcf1bc547680e9fee3198fda7fcec017))
* **tui:** One central view with panels on demand ([a15cf5a](https://github.com/tutilus/afpeek/commit/a15cf5a3b1e6e5b1c165b56ecaf7791e8ac742e8))
* View and edit the whole file in raw hex ([5991cb7](https://github.com/tutilus/afpeek/commit/5991cb7308954f11d120aa8f69e7561d41ff938e))


### Bug Fixes

* **tui:** Show the tree beside the zoomed center ([2e1c4b1](https://github.com/tutilus/afpeek/commit/2e1c4b1325147aa1b6b5f3ab0841283dc10f7669))

## [1.0.0](https://github.com/tutilus/afpeek/compare/v0.1.0...v1.0.0) (2026-12-16)


### Features

* Build the Begin/End tree while indexing and browse it in the TUI ([2e70f88](https://github.com/tutilus/afpeek/commit/2e70f8800002bad24ccf07276457f9941271b98e))
* **core:** Add SfLayout, shared Anomaly type and test field builder ([bd73b8e](https://github.com/tutilus/afpeek/commit/bd73b8e97ccb9ef617ba3f50b8a326da96a5b13c))
* **core:** Add structured field and triplet registry from AFPC references ([3d64f1b](https://github.com/tutilus/afpeek/commit/3d64f1b6af858e9dd7bcad2390c2826d79bc79a0))
* Decode BCOCA bar code descriptors and symbol data ([b8f7440](https://github.com/tutilus/afpeek/commit/b8f7440848f36eae60dfd2295c7d819391480ff2))
* Decode FOCA font resources ([370af8f](https://github.com/tutilus/afpeek/commit/370af8fb6ae1edf9d033e13d8ec537da4e1198e6))
* Decode GOCA segments and drawing orders, across GADs ([3a19959](https://github.com/tutilus/afpeek/commit/3a1995998819ea76bca6b3a451aa739844128171))
* Decode IOCA image segments, across IPDs ([1973d7a](https://github.com/tutilus/afpeek/commit/1973d7a1acac14cd1248b53643a87c83010382b7))
* Decode PTOCA control sequences in presentation text ([bdcaa5b](https://github.com/tutilus/afpeek/commit/bdcaa5b79081f27681020d48a298c6c67cc83827))
* Decode structured fields and show them in hex and decoded views ([10860ef](https://github.com/tutilus/afpeek/commit/10860ef5c055ce6a2a31304fb5f3aed419260ef1))
* Detect RDW envelope and index incrementally in a background thread ([3204916](https://github.com/tutilus/afpeek/commit/32049164559f890931648adabe7ba94cb5483c96))
* Initial structure ([b334294](https://github.com/tutilus/afpeek/commit/b33429474ed465ab9d4fc15829bdfc792b93a133))
* Matches with their page, context and counts by type ([52df569](https://github.com/tutilus/afpeek/commit/52df5690a93562a2843a18de2a96fdb26f02c892))
* Read settings from config.toml and command-line options ([c7600cc](https://github.com/tutilus/afpeek/commit/c7600cc95f927b610b409010ee83887ed43eb37e))
* Release Linux and Windows binaries with release-please ([6dd0900](https://github.com/tutilus/afpeek/commit/6dd0900fb89e9b5e6cea4ab5a1a9e861375839b4))
* Search by text, bytes, field type, name or page, while indexing ([022b56c](https://github.com/tutilus/afpeek/commit/022b56c72e852ee8d5966ed86a3bc805a86aa01d))
* Search by text, bytes, field type, name or page, while indexing ([7b6c343](https://github.com/tutilus/afpeek/commit/7b6c343a61043fc54ab0ab3182fe9de1a54ff228))
* Show anomalies in the TUI and add FOP-generated samples ([def6d75](https://github.com/tutilus/afpeek/commit/def6d75dbb4ed572dba90735b1c7483410776088))
* Summarize the file while it is indexed ([30c0c2e](https://github.com/tutilus/afpeek/commit/30c0c2e601142587c880b1c414659b2b7cf06632))
* Summarize the file while it is indexed ([aaa8fff](https://github.com/tutilus/afpeek/commit/aaa8fff859a0c6ba03c65c69defd580ab412d5d9))
* **tui:** Focus and scroll Info, show what scrolled panels hide ([b58242b](https://github.com/tutilus/afpeek/commit/b58242bd85f24da539f494d9fea7f3669280e251))
* **tui:** List tabs for records, matches and anomalies ([ce8185e](https://github.com/tutilus/afpeek/commit/ce8185e1a8584f9d489a01827025e45440259e30))
* **tui:** Search the selected record's type with * ([e7a7079](https://github.com/tutilus/afpeek/commit/e7a7079e2eeb2a1a32a651b2c5265f7da7b3fcf0))
* **tui:** Search the selected record's type with *, list matches with m ([39a654a](https://github.com/tutilus/afpeek/commit/39a654ad4cbd5baaaf108346c6a026800db3bdde))
* **tui:** Show one view at a time (Overview, Navigate, Inspect) ([3a2ac5a](https://github.com/tutilus/afpeek/commit/3a2ac5a3d5ba7b55bbbdb97a39fd7a82e4b46058))


### Bug Fixes

* **tui:** Tab follows the screen in Z order ([951a9ee](https://github.com/tutilus/afpeek/commit/951a9eef83bf783bb31821b815d891ef9bd578d0))
