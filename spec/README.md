# gitofish specification

This folder is the authoritative description of what gitofish does. The fish version
(`../../gitofish.shell`) and the existing Rust code are *inputs* to this spec, not the
definition of it. Where they disagree with the spec, the spec wins (and if the spec is
wrong, we fix the spec first).

## Status of sections

Every section carries one of these markers:

- **[draft]**   – written down, not yet agreed.
- **[agreed]**  – reviewed and accepted; code and tests must follow it.
- **[agreed, as built]** – agreed, and the code and its tests follow it.
- **[done]**    – a task the spec asked for (an experiment, a hardening step), finished.
- **[open]**    – known gap; see `open-questions.md`.

## Wording

MUST / MUST NOT / SHOULD / MAY are used as in RFC 2119. Behaviour is phrased so that
each statement can become a test in the Vagrant environment ("given X, when Y, then Z").

## Files

| File                       | Contents                                                     |
|----------------------------|--------------------------------------------------------------|
| `01-overview.md`           | Purpose, threat model, terminology, components, modules      |
| `02-push-flow.md`          | The happy path: what happens on fetch and push                |
| `03-installer.md`          | Installing gitofish on a server and configuring it           |
| `04-test-environment.md`   | Vagrant based test setup                                      |
| `05-permissions.md`        | Users, groups, ownership and modes of every file involved     |
| `06-failures-and-hardening.md` | What happens when a step fails: the walk, the deploy record, time limits; git hardening |
| `07-etc-module.md`         | Managing `/etc`: root as file owner, owners in `.gitofish.yml`, apt, validation |
| `08-actions.md`            | Checks before a deploy goes live, actions after it (Q11)     |
| `09-watch.md`              | The periodic check: a timer SYNCs, notifications (Q10)       |
| `91-vm-experiments.md`     | Experiments in the test VM and what they changed (not part of the spec) |
| `90-fish-version.md`       | How the fish version works and what is wrong with it (not part of the spec) |
| `open-questions.md`        | Everything not decided yet, numbered                          |

## References

Gitolite (we will need these often):

- Main documentation index: <https://gitolite.com/gitolite/index.html>
- Overview / concepts:      <https://gitolite.com/gitolite/overview.html>
- Installation:             <https://gitolite.com/gitolite/install.html>
- Basic administration:     <https://gitolite.com/gitolite/basic-admin.html>
- The conf file:            <https://gitolite.com/gitolite/conf.html>
- More on the conf file:    <https://gitolite.com/gitolite/conf-2.html>
- The rc file:              <https://gitolite.com/gitolite/rc.html>
- Options (per repo):       <https://gitolite.com/gitolite/options.html>
- Triggers:                 <https://gitolite.com/gitolite/triggers.html>
- Virtual refs (VREFs):     <https://gitolite.com/gitolite/vref.html>
- Non-core features:        <https://gitolite.com/gitolite/non-core.html>
- Cookbook (incl. repo specific hooks): <https://gitolite.com/gitolite/cookbook.html>
- Emergencies / recovery:   <https://gitolite.com/gitolite/emergencies.html>

Git:

- Hooks:                    <https://git-scm.com/docs/githooks>
- receive-pack (incl. the quarantine environment): <https://git-scm.com/docs/git-receive-pack>
- Submodules:               <https://git-scm.com/docs/gitsubmodules>

Other:

- etckeeper:                <https://etckeeper.branchable.com/>
- Vagrant:                  <https://developer.hashicorp.com/vagrant/docs>
