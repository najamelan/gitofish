# 3. Installer and configuration  [draft]

## 3.1 Starting point

- The admin has SSH access to the server as a user with sudo rights.
- The admin runs a gitofish installer **on the dev machine**. The installer:
  1. Asks which modules to enable.
  2. Generates the required SSH keys.
  3. Installs gitolite and the gitofish files on the server.
  4. Writes the configuration and creates or connects the repositories.
- It guides the admin interactively because there is a lot to configure.
- An alternative is a non-interactive path driven by a configuration file. **[open]** Is
  this needed, and should both paths produce the same config file?

**[open]** Does it run a single command from a GitHub repo over SSH (`curl … | sh`-style)?
Or is the installer a binary on the dev machine that does everything over SSH? See
`open-questions.md`.
