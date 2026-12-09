# Deploying to a server that already hosts websites

This runs the game at your own domain (written `your.domain.example` below; put yours in its
place) next to your existing sites:

- Docker runs one container: the game server (web app + online rooms), listening only on
  `127.0.0.1:8080`, so it isn't reachable from outside directly.
- Your existing nginx gets one new site that forwards `your.domain.example` to it,
  WebSocket included.
- certbot adds the HTTPS certificate, like for your other sites.

Commands assume Ubuntu/Debian and a user with `sudo`.

## 1. DNS

Add an **A record** for the (sub)domain pointing at the server's IP (an AAAA record too if you use
IPv6). Check it before running certbot:

```sh
dig +short your.domain.example      # should print the server's IP
```

## 2. Docker

Either Ubuntu's packages:

```sh
sudo apt update
sudo apt install -y docker.io docker-compose-v2   # Ubuntu 24.04; on older releases use the script below
```

or Docker's official install script (newest version, works everywhere):

```sh
curl -fsSL https://get.docker.com | sudo sh
```

Check: `sudo docker compose version`.

## 3. Swap (small servers only)

Compiling Rust needs a few GB of memory. If the server has less than 4 GB of RAM:

```sh
sudo fallocate -l 4G /swapfile && sudo chmod 600 /swapfile
sudo mkswap /swapfile && sudo swapon /swapfile
echo '/swapfile none swap sw 0 0' | sudo tee -a /etc/fstab
```

The build also needs about 10 GB of free disk (`df -h /`).

## 4. Get the code and start the game server

The folder only holds the source; nginx never serves files from it directly.

```sh
sudo git clone https://github.com/iamrickee/chess-pluss.git /var/www/your.domain.example
cd /var/www/your.domain.example/deploy
sudo docker compose up -d --build          # first build: roughly 10-30 minutes
curl http://127.0.0.1:8080/healthz          # -> "ok, 0 rooms"
```

If the repository is private, `git clone` asks for a login: use a GitHub personal access
token as the password, or add a deploy key.

If port 8080 is already taken on this server, pick another one:
`echo "APP_PORT=8090" | sudo tee .env`, start again, and use that port in the nginx file.

## 5. nginx site

```sh
sudo cp /var/www/your.domain.example/deploy/nginx-site.conf.example \
        /etc/nginx/sites-available/your.domain.example
sudo nano /etc/nginx/sites-available/your.domain.example    # set server_name to your domain
sudo ln -s /etc/nginx/sites-available/your.domain.example /etc/nginx/sites-enabled/
sudo nginx -t && sudo systemctl reload nginx
```

`http://your.domain.example` should now show the game.

## 6. HTTPS with certbot

```sh
sudo certbot --nginx -d your.domain.example
```

Choose the redirect option. certbot adds the `listen 443 ssl` part to the site file and
renews the certificate automatically (like your other sites). Then open
**https://your.domain.example**: online rooms use `wss://` on the same address by themselves.

## Updating to a new version

```sh
cd /var/www/your.domain.example
sudo git pull
cd deploy && sudo docker compose up -d --build
sudo docker image prune -f                  # remove the old image layers
```

The Dockerfile keeps compiled dependencies in Docker's build cache, so updates only
recompile the game's own crates: a few minutes instead of the first build's half hour.
Don't run `docker builder prune` routinely; it empties that cache (fine if disk gets tight,
the next build is just slow again).

Restarting ends online games in progress (rooms live in memory). Players with the old page
open are told to reload when the version changed.

## Several copies on one server (alpha, beta, ...)

Each copy is its own clone in its own folder with a `deploy/.env` naming it and giving it a
free port (`.env` is not committed):

```sh
sudo git clone https://github.com/iamrickee/chess-pluss.git /var/www/beta.domain.example
cd /var/www/beta.domain.example/deploy
printf 'COMPOSE_PROJECT_NAME=beta\nAPP_PORT=8081\n' | sudo tee .env
sudo docker compose up -d --build
curl http://127.0.0.1:8081/healthz
```

Then add a web server site for that domain pointing at its port (steps 5-6), and run
certbot for it. A clone without `.env` is named `deploy` and uses port 8080. The copies
share one build cache, so once one copy has built, the others build quickly too. Keep an
eye on disk space (`df -h /`).

To run a different version in a copy, check out a branch or tag there
(`sudo git checkout v0.2.0`) before building.

## Automatic deploys (GitHub Actions)

Each site follows one branch, and `.github/workflows/deploy.yml` updates it by itself
once CI has passed on a push (or a merged pull request) to that branch:

| Branch | GitHub environment | Site |
|---|---|---|
| `alpha` | `alpha` | the alpha site |
| `beta` | `beta` | the beta site |
| `main` | `production` | production (play) |

Deploying is the last job of CI, after the tests and web build pass. Actions → Deploy → Run workflow
redeploys the branch you pick without waiting for CI; Actions → CI → Run workflow tests first.
A typical release: merge work into `alpha`, then `alpha` into `beta`, then `beta` into `main`.

The workflow connects over SSH, puts that site's clone on its branch at the tested commit,
runs `docker compose up -d --build`, waits for `/healthz` and prunes old images. Until it
is set up, deploy runs end with a notice and change nothing.

**1. A deploy user on the server** that may run Docker and owns the clones (being in the
`docker` group is as powerful as root, so use a key that does nothing else):

```sh
sudo adduser --disabled-password --gecos "" deploy
sudo usermod -aG docker deploy
sudo chown -R deploy: /var/www/alpha.domain.example /var/www/beta.domain.example   # each clone
```

**2. An SSH key just for GitHub**, made on your own computer (no passphrase):

```sh
ssh-keygen -t ed25519 -f deploy_key -N "" -C github-deploy
```

Put `deploy_key.pub` on the server in `/home/deploy/.ssh/authorized_keys` (owned by `deploy`,
mode 600), and check `ssh -i deploy_key deploy@your.server` works. Then get the server's
host key for step 3: `ssh-keyscan your.server`.

**3. Secrets** under the repo's Settings → Secrets and variables → Actions → Secrets:

| Secret | Value |
|---|---|
| `DEPLOY_HOST` | the server's IP or hostname |
| `DEPLOY_USER` | `deploy` |
| `DEPLOY_SSH_KEY` | the whole contents of `deploy_key` (the private key) |
| `DEPLOY_KNOWN_HOSTS` | the output of `ssh-keyscan` |

Then delete the `deploy_key` files from your computer, or keep them somewhere safe.

**4. One environment per site** under Settings → Environments: create `alpha`, `beta` and
`production`, and in each add the **variable** `DEPLOY_DIR` with that site's clone folder
(for example `/var/www/beta.domain.example`). A site without `DEPLOY_DIR` is skipped.
Turning on **Required reviewers** for `production` makes each production deploy wait for
your approval; **Deployment branches** can limit it to `main`.

**5. The `alpha` and `beta` branches** on GitHub, if they don't exist yet:

```sh
git branch alpha main && git branch beta main
git push origin alpha beta
```

Deploy logs are public on a public repo; the workflow prints the commit but never the host
or folder.

## Useful commands

```sh
sudo docker compose ps                      # is it running?
sudo docker compose logs -f                 # server log
sudo docker compose restart
sudo docker compose down                    # stop it
```

## Apache instead of nginx

Do step 5 this way instead (steps 1-4 are the same). Enable the proxy modules once:

```sh
sudo a2enmod proxy proxy_http proxy_wstunnel
```

Create `/etc/apache2/sites-available/your.domain.example.conf`:

```apache
<VirtualHost *:80>
    ServerName your.domain.example
    ProxyPreserveHost On
    ProxyTimeout 300
    # The WebSocket line must come before the catch-all "/" line.
    ProxyPass        /ws ws://127.0.0.1:8080/ws
    ProxyPass        /   http://127.0.0.1:8080/
    ProxyPassReverse /   http://127.0.0.1:8080/
</VirtualHost>
```

Then enable it and add HTTPS:

```sh
sudo a2ensite your.domain.example
sudo apache2ctl configtest && sudo systemctl reload apache2
sudo certbot --apache -d your.domain.example
```

## A server without a web server

On a fresh machine with nothing on ports 80/443, the simplest is Caddy in front of the
container (it fetches certificates by itself). Ask, or see the Caddy docs for
`reverse_proxy 127.0.0.1:8080`.
