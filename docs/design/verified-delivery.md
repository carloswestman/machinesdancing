# Verified delivery — notes

**Status: notes, not a design yet.** What we've worked out so far, kept so the design starts from it.
Nothing here is decided until the design is written and reviewed.

## Why

With agents writing the code, the limit on throughput is no longer writing it but trusting it: every
merge and every deploy waits for the human, because the only verification independent of the agent
that wrote the change is the human (or the human's own assistant, running things from their
terminal). Make that verification formal and independent, and merging and deploying can follow it.

## The principle: whoever writes a change never verifies it

| Stage | Who | Independent because |
|---|---|---|
| **Write** | a worker | — |
| **Verify** | a runner the platform owns, not an agent | It runs the change's exact commit in a clean, reproducible sandbox, and records the result against that commit where no agent can touch it. |
| **Judge** | a reviewer role (comment only, perhaps another model or vendor) and **rules** | The reviewer only reads and comments; whether to merge is a rule over facts, not one agent's say-so. |
| **Deliver** | the platform, in stages | Staging first, drills there, then production with a health check, and an automatic rollback on failure. |

## What makes verification formal

- **The bar is main's, not the change's.** Main's suite must still pass on the change's commit; a
  change that deletes or weakens tests is flagged, or anything could "pass".
- **New code is tested.** Coverage of the changed lines; later, mutation testing on the changed code,
  to catch tests that assert nothing.
- **Drills are acceptance tests.** The host drills done by hand (cutting a host's link mid-turn, the
  redo, the separation between instances, park and wake) become scripted drills on a staging setup.
- **Results are immutable and tied to a commit**, reproducible, and a flaky test is quarantined, not
  retried until green.
- **Risk classes by path.** Docs, tests and UI may merge on verification; barre, credentials,
  isolation (jete), and the hosts' configuration (Ansible) always need the human.

## The test runner

Today the host-only tests (KVM, a real sshd, systemd sandboxes, root) are run by a human on a VM
host. An automated runner can't run agent-written code with that access: it needs an unprivileged
user with no sudo, or a throwaway VM with access to KVM, for the tests that need more. Which tests
can run where is the runner's main design question. The runner is also the project's CI.

## Merging by rule, not by an executive agent

An agent with permission to approve and merge was considered: a lead with "executive" permissions. It
reads text written by other agents (diffs, descriptions, comments) and would act on it with no human
in between, so a confused or compromised worker could argue it into an approval. And where merging
deploys (CI/CD to production), a merge *is* production access. The safer shape is a rule that merges
only when facts line up: the reviewer approved, the runner's checks are green on that commit, the
change is in an allowed risk class, the repo is one where merging doesn't deploy, and it is recorded
with a one-click revert. The allowed classes widen as the record shows they hold. This changes
principle 8 (the human's review stays the human's) for those classes, on purpose, when it's built.

## Delivery, and the harness deploying itself

- **Staging first**: a second host or a staging instance takes the change and runs the drills.
- **Deploys that never cut work**: drain (start no new turns, let running ones end, then restart),
  later turns that survive a restart.
- **Rollback**: the previous release is kept, and a watchdog reverts if the health checks fail after
  a deploy. The harness must never be able to deploy itself into a state it can't recover from.

## How it relates to the rest

- It absorbs "what a lead needs to review and command" (the test runner, comment-only reviews, a
  read-only ops view, events about other tickets, a queue policy) and "CI on pull requests".
- **Local models need it** ([local-models.md](local-models.md)): a weaker model's work is usable
  exactly when verification is strong and independent of it.

## Stages, each useful alone

1. The independent test runner (and CI).
2. The reviewer role, and merging by rule for the lowest-risk classes.
3. Staging and scripted drills.
4. Automatic deploy, with drain and rollback.
