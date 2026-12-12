# A test server with Vagrant

To try gitofish before you rent a server, run the [tutorial](tutorial.md) against a virtual machine
on your own computer. [Vagrant](https://developer.hashicorp.com/vagrant) with VirtualBox makes one in
a few minutes.

## The VM

In an empty folder outside the gitofish repository, save this as `Vagrantfile`:

```ruby
Vagrant.configure( "2" ) do |config|
  config.vm.box      = "bento/debian-13"
  config.vm.hostname = "server"

  # The web server's port 80, reachable from your machine as http://localhost:8080/
  config.vm.network "forwarded_port", guest: 80, host: 8080
end
```

Start it:

```sh
vagrant up
```

## Reaching it with plain ssh

`vagrant ssh` logs you in as the user `vagrant`, but the installer, git and gitolite need a host name
that plain `ssh` understands, for any user. Vagrant prints the settings it uses itself; give them a
name in your ssh configuration:

```sh
vagrant ssh-config --host gitofish-vm >> ~/.ssh/config
```

That appends something like this:

```text
Host gitofish-vm
  HostName 127.0.0.1
  User vagrant
  Port 2222
  UserKnownHostsFile /dev/null
  StrictHostKeyChecking no
  PasswordAuthentication no
  IdentityFile /home/you/vm/.vagrant/machines/default/virtualbox/private_key
  IdentitiesOnly yes
  LogLevel FATAL
  PubkeyAcceptedKeyTypes +ssh-rsa
  HostKeyAlgorithms +ssh-rsa
```

The port is `2222` unless another VM has it already: then Vagrant picks the next free one, which is
why the settings come from Vagrant rather than from this page.

`IdentitiesOnly yes` means ssh offers only the keys listed. The key Vagrant generated logs you in as
`vagrant`. gitolite only knows **your own** key, so add it to the same block, as its last line:

```text
  IdentityFile ~/.ssh/id_ed25519
```

Check it:

```sh
ssh gitofish-vm sudo -n true && echo ok
```

`ssh gitcontent@gitofish-vm info` works too, once gitofish is installed (step 5).

## Following the tutorial

Wherever the tutorial writes the server's name, use the name from your ssh configuration:

| The tutorial | With Vagrant |
|---|---|
| `admin@server.example.org` | `gitofish-vm` (the user `vagrant`, from the ssh configuration) |
| `gitcontent@server.example.org` | `gitcontent@gitofish-vm` |
| `http://server.example.org/` | `http://localhost:8080/` |

In step 1, sudo already works without a password: Vagrant's boxes are set up that way. In step 3,
`server.yml` names the host the same way:

```yaml
server:
  host: gitofish-vm
```

Leave `server_name` in the nginx configuration of step 6 as it is: with the default site removed,
nginx serves this one for any name.

## Starting over

```sh
vagrant destroy --force
```

Then remove the `Host gitofish-vm` block from `~/.ssh/config`: the next `vagrant up` may use another
port and key, so run `vagrant ssh-config --host gitofish-vm` again after it.
