<script setup lang="ts">
// The whole stack as it stands in December 2026: what each tool is built on, layer by layer.
// Sources: crates/*/Cargo.toml, docs/design/{jete,barre,mime,regisseur,web-app}.md,
// web/package.json, scripts/build-rootfs (static musl binaries).
const tools = [
  { name: 'jete', role: 'µVM manager' },
  { name: 'barre', role: 'egress, TLS, credentials' },
  { name: 'mime', role: 'message bus' },
] as const

const layers = [
  {
    label: 'Isolation',
    jete: '<b>Firecracker</b> + <b>jailer</b> on <b>KVM</b>: chroot, cgroup v2, PID namespace, a uid per µVM',
    barre: '<b>systemd</b> sandbox: own user, no capabilities, seccomp, read-only <code>/</code>',
    mime: 'root-only control socket; a <b>viewer socket</b> for loge',
  },
  {
    label: 'Network',
    jete: 'a <b>tap</b> per µVM · <b>nftables</b>: one table, <code>inet jete</code>',
    barre: 'nftables redirect → <code>SO_ORIGINAL_DST</code> · DNS · <b>SNI</b> · <b>rustls</b> + its own CA, only to add a credential',
    mime: 'no IP at all: <b>vsock</b> and Unix sockets',
  },
  {
    label: 'State',
    jete: '<b>XFS reflinks</b> · <b>pidfd</b> to stop · <b>flock</b> to allocate',
    barre: 'policy files in <code>/run/barre</code> · JSON lines → <b>journald</b>',
    mime: '<b>JSON Schema</b> per type · append-only record and inboxes in <code>/var/lib/mime</code>',
  },
  {
    label: 'To the guest',
    jete: '<b>vsock</b> 1024, to jete-agent',
    barre: 'the <b>tap</b>: all TCP, and UDP 53',
    mime: '<b>vsock</b> 1025: the socket is the sender\'s identity',
  },
]
</script>

<template>
  <div class="st-grid">
    <div />
    <div class="st-box st-built st-tool st-span3">
      <ToolIcon name="webapp" />
      <div><b>loge</b> (the web app) · <b>hyper</b> server + <b>React</b>/TypeScript (Vite, React Flow, Recharts) · tailnet address only · viewer sockets, no root</div>
    </div>
    <div class="st-guest-title">Inside each µVM</div>

    <div />
    <div class="st-box st-built st-tool st-span3">
      <ToolIcon name="regisseur" />
      <div><b>regisseur</b> · control plane: tickets in git, roles, rules, budgets; spawns agents; polls GitHub with its own App</div>
    </div>

    <div class="st-guest">
      <div class="st-box"><span>Claude Code, via a harness adapter</span></div>
      <div class="st-box st-built"><span><b>mime</b> CLI + a skill</span></div>
      <div class="st-box st-built st-tool"><ToolIcon name="jete-agent" /><div><b>jete-agent</b><div class="st-role">exec, pty, ready</div></div></div>
      <div class="st-box"><span>Ubuntu 26.04 · systemd · <b>Linux 6.18</b></span></div>
      <div class="st-box"><span>Firecracker: virtio block, net, vsock</span></div>
    </div>

    <div />
    <div v-for="t in tools" :key="t.name" class="st-box st-tool st-built">
      <ToolIcon :name="t.name" />
      <div><b>{{ t.name }}</b><div class="st-role">{{ t.role }}</div></div>
    </div>

    <template v-for="l in layers" :key="l.label">
      <div class="st-label">{{ l.label }}</div>
      <div class="st-box" v-html="l.jete" />
      <div class="st-box" v-html="l.barre" />
      <div class="st-box" v-html="l.mime" />
    </template>

    <div class="st-label">Code</div>
    <div class="st-box st-span3"><b>Rust</b>, static musl binaries: <b>tokio</b> · <b>rustix</b> · <b>hyper</b> · <b>rustls</b> · ~23k lines, plus ~11k of TypeScript</div>
    <div class="st-label">Host</div>
    <div class="st-box st-span4"><b>Linux 7.0</b> · KVM · Ubuntu Server 26.04 · set up by <b>Ansible</b></div>
    <div class="st-label">Hardware</div>
    <div class="st-box st-span4">hemlock, a mini PC at home: i5-10500T, 16 GB</div>
  </div>
</template>

<style scoped>
.st-box { border: 1px solid #9ca3af; border-radius: 6px; padding: 0.2rem 0.45rem; background: #fff; line-height: 1.28; }
.st-built { background: #d1fae5; border-color: #059669; color: #064e3b; }
.st-tool { display: flex; align-items: center; gap: 0.45rem; }
.st-role { font-size: 0.85em; opacity: 0.8; }
.st-label { font-size: 0.82em; text-transform: uppercase; letter-spacing: 0.04em; color: #6b7280; align-self: center; }
.st-box :deep(code) { font-size: 0.95em; padding: 0 0.15em; }
.st-box :deep(.tool-icon) { width: 1.7rem; height: 1.7rem; flex: none; }
.st-box :deep(.tool-icon svg) { width: 1.1rem; height: 1.1rem; }
.st-grid { display: grid; grid-template-columns: 5rem 1fr 1fr 1fr 10.5rem; gap: 0.28rem 0.4rem; font-size: 0.62rem; }
.st-span3 { grid-column: span 3; }
.st-span4 { grid-column: span 4; }
.st-guest-title { grid-column: 5; grid-row: 1; font-weight: 700; padding-left: 0.8rem; align-self: end; }
.st-guest { grid-column: 5; grid-row: 2 / span 7; display: flex; flex-direction: column; gap: 0.28rem; padding-left: 0.8rem; border-left: 2px dashed #9ca3af; }
.st-guest .st-box { flex: 1; display: flex; align-items: center; }
</style>
