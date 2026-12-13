# Architecture d'afpeek-core

`afpeek-core` est la bibliothèque AFP d'afpeek. Elle n'a aucune dépendance à une interface. Le TUI, et plus tard le CLI et le serveur MCP, n'en sont que des clients. Elle est conçue pour être publiée et réutilisée seule (voir CLAUDE.md, « Dépôt et découpage »).

Les pages citées renvoient aux références de `docs/references/`, en pages imprimées.

## Principes

1. **Tout travaille sur `&[u8]`.** Le mmap fournit une tranche du fichier entier, et le cœur lit dedans sans rien copier.
2. **Le cœur est synchrone et n'a pas de thread.** Les traitements longs (indexation, recherche) avancent par étapes avec `advance(budget)`, qui reprend là où il s'était arrêté. Chaque frontend choisit comment les faire tourner : un thread en arrière-plan pour le TUI, une exécution d'un seul trait pour le CLI, une tâche async pour le MCP.
3. **Tout ce qui est décodé porte sa plage d'octets dans le fichier.** Une seule structure sert aux encadrés colorés de la vue hexa, à la vue d'interprétation, à leur synchronisation et aux fiches d'information. C'est aussi ce qui permettra l'édition et l'extraction.
4. **On ne s'arrête jamais sur une erreur de format.** Seule l'ouverture du fichier renvoie un `Result`. Tout le reste produit un résultat accompagné d'une liste d'`Anomaly`.
5. **Pas de travail au démarrage au-delà du nécessaire.** Le registre est fait de tables `static` (rien à analyser au lancement). Seul l'index est construit, et l'interface peut s'en servir avant qu'il soit terminé.

## Modules

```
afpeek-core
├── file        AfpFile : le fichier mappé en mémoire
├── envelope    Envelope, detect() : découpage du fichier en enregistrements
├── introducer  Introducer, SfId, SfLayout
├── registry    SfDef, FieldDef, FieldType, TripletDef, Spec : la description des champs
├── ebcdic      CodePage, decode()
├── index       IndexBuilder, Index, Record, RecIdx
├── tree        Tree, Node, NodeKind, NodeId : la hiérarchie
├── decode      Decoded, Part, Role, Value : le décodage à la demande
├── search      Query, Searcher, Hit
└── anomaly     Anomaly, AnomalyKind
```

Dépendances externes : `memmap2`, et `memchr` pour la recherche.

### file

`AfpFile::open(path) -> io::Result<AfpFile>` et `bytes() -> &[u8]`. Le fichier n'est jamais chargé entièrement : le système charge les pages à la demande.

### envelope : comment le fichier est découpé en enregistrements

Un fichier AFP n'a pas toujours la même enveloppe :

- **Flux de structured fields** : chaque enregistrement commence par `0x5A`, suivi d'un introducer dont la longueur donne la position de l'enregistrement suivant. C'est le cas le plus courant.
- **Enregistrements à préfixe de longueur** (RDW, issus d'un transfert z/OS en format variable) : chaque enregistrement est précédé de 4 octets de longueur. Le `0x5A` suit ce préfixe.
- **Documents mixtes** (LineData ch. 4, p. 39 ; « X'5A' Carriage Control Character ») : des enregistrements de line data s'intercalent entre les structured fields. Le `0x5A` est alors un caractère de contrôle qui distingue un structured field d'une ligne de données. Une ligne de données n'est délimitable que si l'enveloppe le permet : préfixe de longueur, ou séparateur de lignes en format stream (LineData ch. 2, p. 5).

```rust
pub enum Envelope { Sf, Rdw, /* plus tard : LineStream { separator } */ }
pub fn detect(data: &[u8]) -> Envelope;  // examine le début du fichier
```

L'enveloppe ne fait que découper : elle donne la plage de chaque enregistrement. L'index s'en sert pour avancer.

### introducer

`Introducer` et `SfId` existent déjà. `SfLayout` découpe un structured field en zones physiques (MO:DCA ch. 3, p. 24) :

```rust
pub struct SfLayout {
    pub prefix: Range<u64>,              // le 0x5A, et le RDW s'il y en a un
    pub introducer: Range<u64>,          // 8 octets
    pub extension: Option<Range<u64>>,   // flag bit 0 ; le 1er octet donne la longueur (≤ 255)
    pub data: Range<u64>,
    pub padding: Option<Range<u64>>,     // flag bit 4 ; longueur dans le dernier octet,
                                         // ou dans les 2 octets précédant un X'00' final
}
impl SfLayout { pub fn compute(data: &[u8], rec: &Record) -> (SfLayout, Vec<Anomaly>); }
```

On le calcule à la demande, puisque connaître la taille du padding oblige à lire la fin du champ.

### registry : la description des champs pilotée par les données

Le registre reprend la forme des tables de syntaxe des références (colonnes Offset, Type, Name, Range, Meaning, M/O) :

```rust
pub struct SfDef {
    pub id: SfId,
    pub acronym: &'static str,          // "BPG"
    pub name: &'static str,             // "Begin Page"
    pub spec: Spec,                     // où le champ est décrit
    pub fields: &'static [FieldDef],
    pub triplets: bool,                 // des triplets suivent les champs fixes
    pub content: Option<Content>,       // plus tard : PTOCA, IOCA, GOCA… pour les champs de données
}
pub struct Spec { pub doc: SpecDoc, pub page: u16 }  // SpecDoc : Modca, Foca, LineData, Ipds, Ptoca…
pub struct FieldDef {
    pub offset: u16, pub len: FieldLen, pub name: &'static str,
    pub ty: FieldType, pub meaning: &'static str, pub mandatory: bool,
}
pub enum FieldType {
    Char, Ubin, Sbin, Undf,
    Code(&'static [(u32, &'static str)]),
    Bits(&'static [BitDef]),
}
pub struct TripletDef { pub id: u8, pub name: &'static str, pub spec: Spec, pub fields: &'static [FieldDef] }

pub fn sf(id: SfId) -> Option<&'static SfDef>;
pub fn triplet(id: u8) -> Option<&'static TripletDef>;
pub fn sf_type(id: SfId) -> SfType;          // Begin, End, Descriptor, Data… (2e octet de l'ID)
pub fn sf_category(id: SfId) -> SfCategory;  // Page, Document, Image… (3e octet de l'ID)
```

Sources :

- Les noms viennent des tables 53 à 56 du MO:DCA (annexe E, p. 663).
- Les champs de police, de line data et d'IPDS ont leur identifiant enregistré dans le MO:DCA, mais leur syntaxe est décrite dans leur propre référence. C'est pour cela que `Spec` désigne le document en plus de la page.

On remplit le registre progressivement : tous les noms d'abord, puis la syntaxe détaillée champ par champ. `sf_type` et `sf_category` donnent un nom et une couleur même aux champs qui ne sont pas encore décrits.

### ebcdic

`CodePage` vaut `Cp500` par défaut, avec `Cp037` en option. Chaque page de codes est une table de 256 entrées. Plus tard, le triplet X'01' (Coded Graphic Character Set Global ID) indiquera la page de codes réelle.

### index : un seul passage, incrémental

```rust
pub struct RecIdx(u32);               // numéro d'enregistrement dans l'index
pub struct Record {                   // 16 octets
    pub offset: u64,                  // début de l'enregistrement (préfixe compris)
    pub length: u16,                  // longueur annoncée
    pub id: SfId,                     // SfId::LINE_DATA pour une ligne de données
    pub flags: u8,
}

pub struct IndexBuilder<'a> { … }
impl<'a> IndexBuilder<'a> {
    pub fn new(data: &'a [u8], envelope: Envelope) -> Self;
    pub fn advance(&mut self, budget_bytes: usize) -> Progress;
    pub fn snapshot(&self) -> (&Index, &Tree);   // l'interface affiche déjà ce qui est indexé
    pub fn finish(self) -> (Index, Tree);
}
pub struct Index { pub records: Vec<Record>, pub anomalies: Vec<Anomaly> }
impl Index {
    pub fn at_offset(&self, off: u64) -> Option<RecIdx>;  // dichotomie : synchronisation de la vue hexa
}
```

Le passage d'indexation fait trois choses à la fois :

- il note chaque enregistrement ;
- il resynchronise après un octet inattendu, en sautant au `0x5A` suivant et en enregistrant une anomalie ;
- il construit la hiérarchie avec une pile de Begin/End, en lisant au passage les 8 octets de nom des champs Begin.

**Mémoire.** Un enregistrement coûte 16 octets. Un fichier de 4 Go avec des champs de 200 octets en moyenne en compte environ 20 millions, soit à peu près 320 Mo d'index. On mesurera sur de vrais fichiers avant d'optimiser. Une piste : stocker l'identifiant sur 2 octets quand il commence par `D3`, ce qui ramène l'enregistrement à 12 octets.

### tree : la hiérarchie

```rust
pub struct Node {
    pub kind: NodeKind,
    pub name: Option<[u8; 8]>,       // nom EBCDIC brut, décodé seulement pour l'affichage
    pub begin: RecIdx,
    pub end: Option<RecIdx>,         // None si le End manque, avec une anomalie
    pub parent: Option<NodeId>,
}
pub enum NodeKind {
    PrintFile, ResourceGroup, Resource, Document, PageGroup, Page,
    ActiveEnvironmentGroup, Overlay, PageSegment, Object(ObjectKind), Other(SfId),
}
impl Tree {
    pub fn pages(&self) -> &[NodeId];                    // « aller à la page N »
    pub fn node_of(&self, rec: RecIdx) -> Option<NodeId>; // fil d'Ariane de la position courante
}
```

Les nœuds sont rangés dans un `Vec` à plat, chacun pointant vers son parent. Un End sans Begin correspondant, ou un Begin jamais fermé, produit une anomalie, mais l'arbre est quand même construit.

### decode : le décodage à la demande

Le décodage n'est appelé que pour les enregistrements visibles ou sélectionnés :

```rust
pub fn decode(data: &[u8], rec: &Record, cp: CodePage) -> Decoded;

pub struct Decoded { pub def: Option<&'static SfDef>, pub parts: Vec<Part>, pub anomalies: Vec<Anomaly> }
pub struct Part {
    pub range: Range<u64>,
    pub role: Role,
    pub label: Cow<'static, str>,
    pub value: Value,
    pub children: Vec<Part>,          // un triplet contient ses champs
}
pub enum Role  { Prefix, Introducer, Extension, Field, Triplet, Padding, Unparsed }
pub enum Value {
    None, Text(String), Unsigned(u64), Signed(i64), Bytes,
    Code { raw: u32, meaning: Option<&'static str> },
    Bits { raw: u32, set: Vec<&'static str> },
}
```

- Le `Role` détermine la couleur de l'encadré.
- `Unparsed` couvre ce que le registre ne sait pas encore décrire : le décodage est partiel, mais il ne bloque jamais.
- Les triplets sont lus par une boucle générique : 1 octet de longueur (incluse), 1 octet d'identifiant, puis les données. Un triplet de longueur invalide produit une anomalie, et le reste de la zone passe en `Unparsed`.
- Les repeating groups (MO:DCA ch. 3) seront décrits dans le registre par un `FieldLen` répété.

### search : la recherche incrémentale

```rust
pub enum Query {
    SfType(SfId), Name(String), Bytes(Vec<u8>), Page(u32),
    Text { text: String, encoding: TextEncoding },   // Ebcdic(CodePage) | Ascii
}
pub struct Searcher<'a> { … }
impl Searcher<'_> { pub fn advance(&mut self, budget_bytes: usize) -> Vec<Hit>; }
pub struct Hit { pub rec: RecIdx, pub range: Range<u64> }
```

- `SfType`, `Name` et `Page` parcourent l'index ou la hiérarchie : la réponse est quasi immédiate.
- `Bytes` et `Text` balaient le mmap avec `memchr::memmem`. Chaque occurrence est rattachée à son enregistrement grâce à `Index::at_offset`.

### anomaly

`Anomaly { offset: u64, kind: AnomalyKind }` est un type commun à l'enveloppe, à l'index, à la hiérarchie et au décodage. Exemples de `kind` : `MissingCarriageControl`, `BadLength`, `UnmatchedEnd`, `MissingEnd`, `BadExtension`, `BadPadding`, `BadTriplet`.

## Prévu dans l'architecture, sans être construit maintenant

- **Champs segmentés** (flag bit 2, MO:DCA ch. 3 p. 24) : un même paramètre est réparti sur plusieurs structured fields consécutifs. L'index les marque. Le réassemblage viendra avec les décodeurs OCA, qui en ont besoin.
- **Décodeurs OCA** (PTOCA, IOCA, GOCA, BCOCA, FOCA) : ce seront des sous-modules de `decode`, choisis par `SfDef::content`. Ils produiront eux aussi des `Part`, ce qui permettra de les afficher en encadrés sans code supplémentaire.
- **Édition** : le mmap n'est jamais modifié. Les changements seront une liste de remplacements appliqués par-dessus le fichier, et un writer recalculera les longueurs.
- **Extraction** : on écrira les plages d'octets d'un `Node` (une page, une ressource) à travers ce même writer.
- **Rendu** : il ira dans un crate séparé, `afpeek-render`, à cause de ses dépendances lourdes.

## Tests

- **Fichiers synthétiques** : un constructeur de structured fields, réservé aux tests, fabrique des cas précis (extension, padding, triplets, Begin sans End, octets parasites).
- **Vrais fichiers** : on les place dans `tests/data/private/`, un dossier non versionné, car ils peuvent contenir des données de clients. Les tests qui s'en servent sont ignorés quand le dossier est vide.

## Ordre de construction

1. **Registre, première version** : les noms de tous les SF et triplets (tables 53 et 55 du MO:DCA), `sf_type`, `sf_category`. Dans le TUI, l'acronyme et le nom remplacent l'identifiant brut.
2. **`SfLayout` et le constructeur de tests** : extension et padding, avec leurs anomalies. L'index existant passe sur `Record`.
3. **Enveloppe et index incrémental** : `detect`, la variante RDW, `IndexBuilder::advance`, l'indexation dans un thread du TUI et une barre de progression.
4. **Hiérarchie** : la pile Begin/End dans le passage d'indexation, les noms EBCDIC (`ebcdic`), l'arbre dans le TUI et « aller à la page N ».
5. **Décodage** : `decode` et les triplets génériques, puis la syntaxe complète d'une première série de champs (BDT, BPG, BRS, BR, IPS, MCF, MPS, IOB, BNG…). Dans le TUI, la vue hexa avec les encadrés, la vue d'interprétation synchronisée et la fiche d'info.
6. **Recherche** : `Searcher` et sa saisie dans le TUI.
