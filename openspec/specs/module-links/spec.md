# module-links Specification

## Purpose
Defines which files of a module make links and circles between modules, and which links count as rule findings.

## Requirements

### Requirement: Test files make no links
Files in the `tests/` folder of a module SHALL NOT make links. They MUST NOT count toward circles or rule findings.

#### Scenario: A test uses the factory of another module
- **WHEN** a file in `Modules/Billing/tests/` uses a model of Checkout
- **THEN** no link from Billing to Checkout comes from that file, and no rule finding comes from it

### Requirement: The namespace of a module matches in any case
A class SHALL belong to the module with the longest namespace that the class name starts with, compared without ASCII case, for a declaration and for a reference. Among namespaces that differ only in case, the class SHALL belong to the module whose namespace it spells exactly, or else to the first of those modules.

#### Scenario: A reference in another case
- **WHEN** Billing has the namespace `Modules\Billing` and a file of Checkout names `modules\billing\Models\Invoice`
- **THEN** the file makes a link from Checkout to Billing, and the reference is internal exactly when `Modules\Billing\Models\Invoice` is

#### Scenario: Two namespaces that differ only in case
- **WHEN** one module has the namespace `Acme\Shared` and another `Acme\SHARED`
- **THEN** `Acme\SHARED\Contracts\B` belongs to the second module

### Requirement: The import of a namespace makes no reference
A name that a file names only in `use` statements, that no module declares as a class outside its tests, compared without case, and that some module declares classes inside outside its tests, SHALL make no reference. The module that declares classes inside the name MAY be another than the module the name belongs to. A name that a file uses as a class, in any case, SHALL make a reference at the first line that names it, also when modules declare classes inside it.

#### Scenario: Use of a namespace in another case
- **WHEN** Billing declares `Modules\Billing\Contracts\Gateway` and a file of Checkout has `use modules\billing\Contracts;`
- **THEN** the import makes no reference

#### Scenario: Use of the namespace of a module inside another
- **WHEN** Billing has the namespace `Modules\Billing`, Tax has `Modules\Billing\Tax` and declares `Modules\Billing\Tax\Rate`, and a file of Checkout has `use Modules\Billing\Tax;`
- **THEN** the import makes no reference to Billing

#### Scenario: A class with the name of a namespace
- **WHEN** Billing declares `Modules\Billing\Models\Invoice` and a file of Checkout has `new \Modules\Billing\Models()`
- **THEN** the file makes a reference to `Modules\Billing\Models`

### Requirement: A class has one spelling on every reference
A file that names one class in two cases SHALL make one reference, at the first line that names it. Every reference to one class SHALL carry one spelling: the spelling of the declaration in the module the class belongs to, the first by byte order when it declares two, or else the spelling of the first reference by file path from the folder of the app and then by line.

#### Scenario: One class in two cases in one file
- **WHEN** Billing declares `Modules\Billing\Models\Invoice`, and a file of Checkout names `modules\billing\Models\Invoice` on line 5 and `Modules\Billing\MODELS\INVOICE` on line 9
- **THEN** the file makes one reference, on line 5, to `Modules\Billing\Models\Invoice`

#### Scenario: A class that no file declares
- **WHEN** `app/B.php` of Checkout names `Modules\Billing\events\gone` and `app/D.php` names `modules\billing\Events\Gone`, and no file declares the class
- **THEN** both references carry `Modules\Billing\events\gone`

### Requirement: A rule finding counts only when its modules are on
A link SHALL make a rule finding only when both of its modules are on. A circle SHALL make a finding only when every module in it is on. A module counts as on unless the statuses file turns it off, so a module whose state is unknown counts as on. Boundary MUST still draw a link to or from a module that is off, in the off style.

#### Scenario: A link to a module that is off
- **WHEN** Billing is on, Checkout is off, and Billing uses an internal class of Checkout
- **THEN** no rule finding is counted, and Boundary draws the link in the off style

#### Scenario: An app whose module states are unknown
- **WHEN** the app does not use the file activator and Billing uses an internal class of Checkout
- **THEN** a rule finding is counted

#### Scenario: Both modules on
- **WHEN** Billing and Checkout are on, and Billing uses an internal class of Checkout
- **THEN** a rule finding is counted

### Requirement: Other members of a circle name where it is counted
A circle SHALL be counted once, on the module that carries it (Q4). The Summary of each other member MUST show one line "Part of a circle counted on <module>" (not in the spec), with the name of that module.

#### Scenario: Summary of a member that does not carry the circle
- **WHEN** Checkout carries a circle with Billing and the user opens the Summary of Billing
- **THEN** the Summary reads "Part of a circle counted on Checkout", and the finding count of Billing does not change
