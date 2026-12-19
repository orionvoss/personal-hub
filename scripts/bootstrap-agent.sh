bash <<'PHUB_INSTALL'
set +x
set -euo pipefail
umask 077
die() { printf '%s\n' "$*" >&2; exit 1; }
(( EUID == 0 )) || die '需要 root Bash'
[[ $(uname -s) == Linux && $(uname -m) == x86_64 ]] || die '需要 Linux x86_64'
for tool in cut curl tar gzip sha256sum mktemp install runuser useradd systemctl stat grep; do
    command -v "$tool" >/dev/null || die "缺少 $tool，请安装 curl ca-certificates tar gzip coreutils util-linux passwd systemd grep"
done
[[ -s /etc/ssl/certs/ca-certificates.crt ]] || die '请安装 ca-certificates'
work=$(mktemp -d /tmp/phub-install.XXXXXXXX)
trap 'rm -rf -- "$work"' EXIT
cd "$work"
base=https://github.com/orionvoss/personal-hub/releases
fetch() {
    curl --disable --fail --silent --show-error --location --proto '=https' --proto-redir '=https' \
        --max-redirs 5 --connect-timeout 10 --max-time 240 "$@"
}
manifest=$(fetch "$base/latest/download/personal-hub-agent-linux-x86_64.sha256")
[[ $manifest =~ ^([0-9a-f]{64})\ \ personal-hub-agent-([A-Za-z0-9][A-Za-z0-9._-]{0,63})\.tar\.gz$ ]] || die '发布清单格式错误'
tag=${BASH_REMATCH[2]}
pkg=personal-hub-agent-$tag
fetch --output "$pkg.tar.gz" "$base/download/$tag/$pkg.tar.gz"
sha256sum --check - <<<"$manifest"
tar -xzf "$pkg.tar.gz" --no-same-owner --no-same-permissions
cd "$pkg"
sha256sum --check --strict SHA256SUMS >/dev/null
for file in VERSION scripts/install-agent.sh bin/personal-hub-agent deploy/agent/personal-hub-agent.service; do
    [[ -f $file && ! -L $file ]] && cut -c67- SHA256SUMS | grep -Fx "./$file" >/dev/null || die "安装包缺少校验项 $file"
done
[[ $(<VERSION) == "$tag" ]] || die '版本不一致'
grep -q -- '--token-stdin)' scripts/install-agent.sh || die '当前 Release 尚不支持一次安装，请等待新版 Agent 发布'
bash scripts/install-agent.sh --systemd --server '@ORIGIN@' --server-id '@SERVER@' --token-stdin <<'PHUB_AUTH'
@INSTALL@
PHUB_AUTH
PHUB_INSTALL
