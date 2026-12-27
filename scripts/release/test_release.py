"""Tests for the release scripts, with a temporary git repository and a fake gh."""
import json
import os
import shutil
import subprocess
import sys
import tarfile
import tempfile
import unittest
from pathlib import Path

sys.dont_write_bytecode = True
SCRIPTS = Path(__file__).resolve().parent
sys.path.insert(0, str(SCRIPTS))
from common import MAX_NOTES, Version, assets  # noqa: E402

REPO = "someone/atelier"
ZERO = "0" * 40
RUN_SHA = "a" * 40
MAC, LINUX = "aarch64-apple-darwin", "x86_64-unknown-linux-musl"
WITH_NOTES = "1.0.0-rc.1", "1.0.0-rc.2", "1.0.0-rc.3", "1.0.0-rc.10", "1.0.0", "1.0.1"
NO_NOTES = None, "", "\n \n"


class ReleaseTest(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.home = Path(temporary.name).resolve()
        self.repo = self.home / "work"
        self.bin = self.home / "bin"
        self.bin.mkdir()
        shutil.copy(SCRIPTS / "fake_gh.py", self.bin / "gh")
        (self.bin / "gh").chmod(0o755)
        self.env = {
            "PATH": f"{self.bin}{os.pathsep}{os.environ['PATH']}",
            "HOME": str(self.home),
            "GIT_CONFIG_GLOBAL": os.devnull,
            "GIT_CONFIG_NOSYSTEM": "1",
            "GIT_AUTHOR_NAME": "Test", "GIT_AUTHOR_EMAIL": "test@example.com",
            "GIT_COMMITTER_NAME": "Test", "GIT_COMMITTER_EMAIL": "test@example.com",
            "PYTHONDONTWRITEBYTECODE": "1",
            "FAKE_GH": str(self.home),
            "FAKE_GH_ATTESTATION": json.dumps({
                "--repo": REPO,
                "--signer-workflow": f"{REPO}/.github/workflows/release.yml",
                "--source-ref": "refs/heads/main",
                "--source-digest": RUN_SHA,
            }),
        }
        self.set_releases()
        self.set_pulls()
        self.git("init", "-q", "--bare", self.home / "origin.git", cwd=self.home)
        self.git("init", "-q", "-b", "main", self.repo, cwd=self.home)
        self.git("remote", "add", "origin", self.home / "origin.git")
        self.write("install.sh", "echo fake\n")
        self.write("LICENSE", "license\n")
        self.write("THIRD-PARTY-LICENSES.md", "notices\n")
        (self.repo / "release-notes").mkdir()
        for version in WITH_NOTES:
            self.write_notes(f"notes of {version}\n", version)
        self.first = self.set_version("0.68.1")

    def git(self, *args, cwd=None):
        command = ["git", *map(str, args)]
        done = subprocess.run(command, cwd=cwd or self.repo, env=self.env, check=True, capture_output=True, encoding="utf-8")
        return done.stdout.strip()

    def write(self, name, text):
        (self.repo / name).write_text(text, encoding="utf-8")

    def write_notes(self, text, version="1.0.0"):
        """Write the notes of a version, or remove them if the text is None."""
        name = f"release-notes/{version}.md"
        if text is None:
            (self.repo / name).unlink()
        else:
            self.write(name, text)

    def each_notes_that_are_not_a_file(self):
        notes = self.repo / "release-notes/1.0.0.md"
        notes.unlink()
        notes.symlink_to("1.0.1.md")
        yield "symlink"
        notes.unlink()
        notes.mkdir()
        (notes / "part.md").write_text("notes")
        yield "folder"
        self.git("init", "-q", cwd=notes)
        self.git("commit", "-q", "--allow-empty", "-m", "nested", cwd=notes)
        self.git("rm", "-rq", "--cached", notes)
        yield "submodule"

    def commit(self):
        self.git("add", "-A")
        self.git("commit", "-q", "--allow-empty", "-m", "change")
        self.git("push", "-q", "origin", "main")
        return self.git("rev-parse", "HEAD")

    def set_version(self, version, locked=None):
        self.write("Cargo.toml", f'[package]\nname = "atelier"\nversion = "{version}"\n')
        self.write("Cargo.lock", f'[[package]]\nname = "atelier"\nversion = "{locked or version}"\n')
        return self.commit()

    def tag(self, version, commit="HEAD"):
        self.git("tag", f"v{version}", commit)
        self.git("push", "-q", "origin", f"v{version}")

    def set_releases(self, *releases):
        (self.home / "releases.json").write_text(json.dumps(releases))

    def set_pulls(self, *pulls):
        (self.home / "pulls.json").write_text(json.dumps(pulls))

    def releases(self):
        return json.loads((self.home / "releases.json").read_text())

    def writes(self):
        calls = self.home / "calls.txt"
        lines = calls.read_text().splitlines() if calls.exists() else []
        return [line for line in lines if line.startswith(("api --method", "release create", "release upload", "release edit"))]

    def run_script(self, name, *args, **env):
        output = self.home / "output.txt"
        output.unlink(missing_ok=True)
        done = subprocess.run(
            [sys.executable, SCRIPTS / name, *map(str, args)], cwd=self.repo, capture_output=True, encoding="utf-8",
            env={**self.env, "GITHUB_OUTPUT": str(output), **env},
        )
        self.outputs = {}
        if output.exists():
            for block in output.read_text().split("\nEND_OF_VALUE\n")[:-1]:
                key, value = block.split("<<END_OF_VALUE\n")
                self.outputs[key] = value
        return done

    def passes(self, *args, **env):
        done = self.run_script(*args, **env)
        self.assertEqual(done.returncode, 0, done.stderr)
        return done.stdout

    def fails(self, message, *args, **env):
        done = self.run_script(*args, **env)
        self.assertNotEqual(done.returncode, 0, done.stdout)
        self.assertNotIn("Traceback", done.stderr)
        self.assertIn(message, done.stderr)
        self.assertNotEqual(self.outputs.get("release"), "true")

    def rerun_at(self, commit):
        """Leave the clone as actions/checkout does in a rerun: origin/main points at the commit of the first run."""
        self.git("checkout", "-q", "--detach", commit)
        self.git("update-ref", "refs/heads/main", commit)
        self.git("update-ref", "refs/remotes/origin/main", commit)

    def lose_the_remote(self):
        self.git("remote", "set-url", "origin", self.home / "missing.git")

    def push(self, before, sha):
        return "version.py", "push", "--before", before, "--sha", sha, "--repo", REPO

    def dispatch(self, version, ref="refs/heads/main"):
        return "version.py", "dispatch", "--version", version, "--ref", ref, "--repo", REPO


class Versions(unittest.TestCase):
    def test_orders_release_candidates_by_number_and_before_the_release(self):
        texts = ["0.9.0", "0.10.0", "1.0.0-rc.1", "1.0.0-rc.2", "1.0.0-rc.10", "1.0.0", "1.0.1-rc.1"]
        self.assertEqual([v.text for v in sorted(map(Version.parse, reversed(texts)))], texts)

    def test_rejects_other_formats(self):
        for text in ("1.0", "v1.0.0", "01.0.0", "1.0.0-beta.1", "1.0.0-rc1", "1.0.0-rc.01", "1.0.0+build", "1.0.0\n"):
            with self.subTest(text), self.assertRaises(SystemExit):
                Version.parse(text)


class PlanPush(ReleaseTest):
    def test_merging_the_workflow_itself_releases_nothing(self):
        self.write("release.yml", "new")
        merged = self.commit()
        self.assertIn("the version stays 0.68.1", self.passes(*self.push(self.first, merged)))
        self.assertEqual(self.outputs, {"release": "false"})

    def test_a_changed_version_is_released(self):
        merged = self.set_version("1.0.0-rc.1")
        self.passes(*self.push(self.first, merged))
        self.assertEqual(self.outputs, {"release": "true", "version": "1.0.0-rc.1", "tag": "v1.0.0-rc.1", "sha": merged})

    def test_two_merges_in_a_row_each_release_their_own_version(self):
        one = self.set_version("1.0.0")
        two = self.set_version("1.0.1")
        for before, sha, version in ((self.first, one, "1.0.0"), (one, two, "1.0.1")):
            self.git("checkout", "-q", sha)
            self.passes(*self.push(before, sha))
            self.assertEqual((self.outputs["version"], self.outputs["sha"]), (version, sha))
            self.tag(version, sha)

    def test_each_higher_version_is_released_in_order(self):
        before = self.set_version("0.9.0")
        for version in ("1.0.0-rc.1", "1.0.0-rc.2", "1.0.0-rc.10", "1.0.0"):
            with self.subTest(version):
                merged = self.set_version(version)
                self.passes(*self.push(before, merged))
                self.assertEqual(self.outputs.get("version"), version)
                before = merged

    def test_a_lowered_version_is_not_released(self):
        before = self.set_version("1.0.0")
        for version in ("1.0.0-rc.10", "1.0.0-rc.2", "0.68.1"):
            with self.subTest(version):
                merged = self.set_version(version)
                self.assertIn("not higher", self.passes(*self.push(before, merged)))
                self.assertEqual(self.outputs, {"release": "false"})
                before = merged

    def test_rejects_a_rerun_after_a_revert(self):
        merged = self.set_version("1.0.0")
        self.set_version("0.68.1")
        self.rerun_at(merged)
        self.fails("1.0.0 was reverted", *self.push(self.first, merged))
        self.tag("1.0.0", merged)
        self.fails("1.0.0 was reverted", *self.push(self.first, merged))

    def test_rejects_a_rerun_after_a_revert_and_a_higher_version(self):
        merged = self.set_version("1.0.0")
        reverted = self.set_version("0.68.1")
        self.set_version("1.0.1")
        self.rerun_at(merged)
        self.fails(f"1.0.0 was reverted: main has 0.68.1 at {reverted}", *self.push(self.first, merged))

    def test_releases_only_the_last_merge_of_a_reverted_version(self):
        old = self.set_version("1.0.0")
        reverted = self.set_version("0.68.1")
        new = self.set_version("1.0.0")
        self.write("main.rs", "later")
        self.commit()
        self.rerun_at(new)
        self.passes(*self.push(reverted, new))
        self.assertEqual(self.outputs["sha"], new)
        self.fails("1.0.0 was reverted", *self.push(self.first, old))

    def test_a_higher_version_on_main_is_not_a_revert(self):
        merged = self.set_version("1.0.0-rc.1")
        self.set_version("1.0.0-rc.2")
        self.set_version("1.0.0")
        self.rerun_at(merged)
        self.passes(*self.push(self.first, merged))
        self.assertEqual(self.outputs["sha"], merged)

    def test_a_lower_version_on_a_merged_branch_is_not_a_revert(self):
        merged = self.set_version("1.0.0")
        self.git("checkout", "-q", "-b", "side", self.first)
        self.write("side.rs", "code")
        self.git("add", "-A")
        self.env["GIT_COMMITTER_DATE"] = "2090-01-01T00:00:00Z"
        self.git("commit", "-q", "-m", "side")
        del self.env["GIT_COMMITTER_DATE"]
        self.git("checkout", "-q", "main")
        self.git("merge", "-q", "--no-ff", "-m", "merge", "side")
        self.git("push", "-q", "origin", "main")
        self.passes(*self.push(self.first, merged))
        self.assertEqual(self.outputs["sha"], merged)

    def test_a_tag_named_main_does_not_hide_a_revert(self):
        merged = self.set_version("1.0.0")
        self.set_version("0.68.1")
        self.git("push", "-q", "origin", f"{merged}:refs/tags/main")
        self.fails("1.0.0 was reverted", *self.push(self.first, merged))

    def test_fails_when_main_cannot_be_read(self):
        merged = self.set_version("1.0.0")
        self.lose_the_remote()
        self.fails("git fetch", *self.push(self.first, merged))

    def test_fails_for_a_commit_that_is_not_on_main(self):
        self.git("checkout", "-q", "-b", "side")
        self.write("side.rs", "code")
        side = self.set_version("1.0.0")
        self.fails("not on main", *self.push(self.first, side))

    def test_checks_the_lock_file_when_the_tag_exists(self):
        merged = self.set_version("1.0.0", locked="0.68.1")
        self.tag("1.0.0")
        self.fails("Cargo.lock has atelier 0.68.1", *self.push(self.first, merged))

    def test_does_not_ask_for_pull_requests(self):
        self.passes(*self.push(self.first, self.set_version("1.0.0")))
        self.assertNotIn("/pulls", (self.home / "calls.txt").read_text())

    def test_an_unknown_commit_before_the_push_releases_nothing(self):
        merged = self.set_version("1.0.0")
        for before in (ZERO, "1" * 40):
            with self.subTest(before):
                self.assertIn("run the Release workflow", self.passes(*self.push(before, merged)))
                self.assertEqual(self.outputs, {"release": "false"})

    def test_continues_with_a_tag_at_the_same_commit(self):
        merged = self.set_version("1.0.0")
        self.tag("1.0.0")
        self.passes(*self.push(self.first, merged))
        self.assertEqual(self.outputs["sha"], merged)

    def test_rejects_a_tag_at_another_commit(self):
        self.tag("1.0.0")
        merged = self.set_version("1.0.0")
        self.fails("already exists", *self.push(self.first, merged))

    def test_rejects_a_version_that_is_not_the_highest(self):
        self.tag("1.0.0")
        merged = self.set_version("1.0.0-rc.3")
        self.fails("not higher than the existing tag v1.0.0", *self.push(self.first, merged))

    def test_rejects_a_lock_file_with_another_version(self):
        merged = self.set_version("1.0.0", locked="0.68.1")
        self.fails("Cargo.lock has atelier 0.68.1", *self.push(self.first, merged))

    def test_stops_before_the_tag_without_install_sh(self):
        (self.repo / "install.sh").unlink()
        merged = self.set_version("1.0.0")
        self.fails("install.sh is not in", *self.push(self.first, merged))

    def test_stops_before_the_tag_without_release_notes(self):
        for text in NO_NOTES:
            with self.subTest(text):
                self.write_notes(text)
                merged = self.set_version("1.0.0")
                self.fails("release-notes/1.0.0.md is missing or empty", *self.push(self.first, merged))
                self.write_notes("later")
                self.commit()
                self.fails("release-notes/1.0.0.md is missing or empty", *self.push(self.first, merged))
        self.assertEqual(self.writes(), [])

    def test_stops_before_the_tag_when_the_notes_are_not_a_file(self):
        for kind in self.each_notes_that_are_not_a_file():
            with self.subTest(kind):
                merged = self.set_version("1.0.0")
                self.fails("release-notes/1.0.0.md is not a regular file", *self.push(self.first, merged))

    def test_takes_notes_that_are_an_executable_file(self):
        (self.repo / "release-notes/1.0.0.md").chmod(0o755)
        merged = self.set_version("1.0.0")
        self.assertIn("100755 blob", self.git("ls-tree", merged, "--", "release-notes/1.0.0.md"))
        self.passes(*self.push(self.first, merged))

    def test_stops_before_the_tag_when_the_notes_are_not_utf_8(self):
        (self.repo / "release-notes/1.0.0.md").write_bytes("노트".encode("cp949"))
        merged = self.set_version("1.0.0")
        self.fails("release-notes/1.0.0.md is not UTF-8", *self.push(self.first, merged))

    def test_stops_before_the_tag_when_the_notes_are_too_long(self):
        korean, rest = divmod(MAX_NOTES, len("가".encode()))
        longest = "가" * korean + "a" * rest
        self.write_notes(longest)
        self.passes(*self.push(self.first, self.set_version("1.0.0")))
        for notes in ("a" * (MAX_NOTES + 1), longest + "a"):
            with self.subTest(notes[0]):
                self.write_notes(notes)
                merged = self.set_version("1.0.0")
                self.fails(f"release-notes/1.0.0.md has {MAX_NOTES + 1} bytes", *self.push(self.first, merged))

    def test_does_nothing_for_a_published_version(self):
        merged = self.set_version("1.0.0")
        self.tag("1.0.0")
        self.set_releases(
            {"tag_name": "v0.9.0", "draft": False, "prerelease": False},
            {"tag_name": "v1.0.0", "draft": False, "prerelease": False},
        )
        self.assertIn("already published", self.passes(*self.push(self.first, merged)))
        self.assertEqual(self.outputs, {"release": "false"})


class PlanDispatch(ReleaseTest):
    def pull(self, commit, merged_at="2026-01-01T00:00:00Z", source=REPO, version="1.0.0"):
        head = {"ref": f"release/{version}", "user": {"login": source.split("/")[0]}, "repo": {"full_name": source}}
        return {"base": {"ref": "main"}, "head": head, "merged_at": merged_at, "merge_commit_sha": commit}

    def merge_release(self, version="1.0.0", **pull):
        commit = self.set_version(version)
        self.set_pulls(self.pull(commit, version=version, **pull))
        return commit

    def releases_commit(self, version, commit):
        self.passes(*self.dispatch(version))
        self.assertEqual(self.outputs, {"release": "true", "version": version, "tag": f"v{version}", "sha": commit})

    def test_releases_the_squash_commit_and_nothing_merged_later(self):
        merged = self.merge_release()
        self.write("main.rs", "later")
        self.commit()
        self.releases_commit("1.0.0", merged)

    def test_continues_from_an_existing_tag_after_main_moved_on(self):
        tagged = self.merge_release()
        self.git("tag", "-a", "-m", "annotated", "v1.0.0")
        self.set_version("1.0.1")
        self.tag("1.0.1")
        self.releases_commit("1.0.0", tagged)

    def test_rejects_the_version_on_main_without_a_release_pull_request(self):
        self.fails("no merged pull request from release/0.68.1", *self.dispatch("0.68.1"))
        self.tag("0.68.1")
        self.fails("no merged pull request from release/0.68.1", *self.dispatch("0.68.1"))

    def test_rejects_a_pull_request_that_was_closed_without_a_merge(self):
        self.merge_release(merged_at=None)
        self.fails("no merged pull request", *self.dispatch("1.0.0"))

    def test_rejects_a_branch_of_the_same_name_in_a_fork(self):
        for source in ("other/atelier", "someone/fork"):
            with self.subTest(source):
                self.merge_release(source=source)
                self.fails("no merged pull request", *self.dispatch("1.0.0"))

    def test_rejects_a_branch_of_a_deleted_repository(self):
        pull = self.pull(self.set_version("1.0.0"))
        pull["head"]["repo"] = None
        self.set_pulls(pull)
        self.fails("no merged pull request", *self.dispatch("1.0.0"))

    def test_rejects_a_reverted_version_without_a_tag(self):
        self.merge_release()
        self.set_version("0.68.1")
        self.fails("main has 0.68.1, not 1.0.0", *self.dispatch("1.0.0"))

    def test_rejects_a_tagged_version_after_a_revert(self):
        merged = self.merge_release()
        self.tag("1.0.0")
        self.set_version("0.68.1")
        self.fails("1.0.0 was reverted", *self.dispatch("1.0.0"))
        self.set_version("1.0.1")
        self.fails("1.0.0 was reverted", *self.dispatch("1.0.0"))
        self.rerun_at(merged)
        self.fails("1.0.0 was reverted", *self.dispatch("1.0.0"))

    def test_reads_main_from_the_remote(self):
        merged = self.merge_release()
        self.set_version("0.68.1")
        self.rerun_at(merged)
        self.fails("main has 0.68.1, not 1.0.0", *self.dispatch("1.0.0"))
        self.lose_the_remote()
        self.fails("git fetch", *self.dispatch("1.0.0"))

    def test_releases_the_last_merge_after_a_revert(self):
        first = self.merge_release()
        self.set_version("0.68.1")
        second = self.set_version("1.0.0")
        self.set_pulls(
            self.pull(first, "2026-01-01T00:00:00Z"),
            self.pull(second, "2026-01-03T00:00:00Z"),
            self.pull(first, None),
            self.pull(first, "2026-01-02T00:00:00Z"),
        )
        self.releases_commit("1.0.0", second)

    def test_rejects_a_tag_at_another_commit(self):
        self.merge_release()
        self.tag("1.0.0", self.first)
        self.fails(f"v1.0.0 already exists at {self.first}", *self.dispatch("1.0.0"))

    def test_rejects_a_merge_commit_with_another_version(self):
        other = self.set_version("0.69.0")
        self.set_version("1.0.0")
        self.set_pulls(self.pull(other))
        self.fails("has 0.69.0, not 1.0.0", *self.dispatch("1.0.0"))

    def test_rejects_a_release_pull_request_that_did_not_raise_the_version(self):
        self.write("main.rs", "code")
        self.merge_release("0.68.1")
        self.fails("did not raise the version", *self.dispatch("0.68.1"))
        self.merge_release("0.5.0")
        self.fails("did not raise the version", *self.dispatch("0.5.0"))

    def test_releases_a_merge_commit(self):
        self.git("checkout", "-q", "-b", "release/1.0.0")
        self.set_version("1.0.0")
        self.git("checkout", "-q", "main")
        self.write("main.rs", "code")
        self.commit()
        self.git("merge", "-q", "--no-ff", "-m", "merge", "release/1.0.0")
        self.git("push", "-q", "origin", "main")
        merged = self.git("rev-parse", "HEAD")
        self.set_pulls(self.pull(merged))
        self.releases_commit("1.0.0", merged)

    def test_rejects_a_rebase_merge_whose_last_commit_does_not_raise_the_version(self):
        self.set_version("1.0.0", locked="0.68.1")
        self.merge_release("1.0.0")
        self.fails("did not raise the version", *self.dispatch("1.0.0"))

    def test_rejects_a_merge_commit_outside_main(self):
        self.git("checkout", "-q", "-b", "side")
        self.write("side.txt", "side")
        self.merge_release()
        self.git("checkout", "-q", "main")
        self.set_version("1.0.0")
        self.fails("not on main", *self.dispatch("1.0.0"))

    def test_never_prints_the_given_version_as_a_workflow_command(self):
        self.fails("## [error]stop", *self.dispatch("1.0.0\n##[error]stop"))

    def test_rejects_another_branch(self):
        self.merge_release()
        self.fails("run this workflow on main", *self.dispatch("1.0.0", ref="refs/heads/side"))


class PullRequest(ReleaseTest):
    COMMAND = "version.py", "pull-request", "--head", "HEAD", "--base"

    def described(self, title="chore(release): 1.0.0", branch="release/1.0.0", source=REPO, target="main"):
        return {"TITLE": title, "HEAD_BRANCH": branch, "HEAD_REPO": source, "BASE_BRANCH": target, "GITHUB_REPOSITORY": REPO}

    def accepts(self, base=None, **described):
        self.passes(*self.COMMAND, base or self.first, **self.described(**described))

    def rejects(self, message, **described):
        self.fails(message, *self.COMMAND, self.first, **self.described(**described))

    def test_accepts_a_version_pull_request(self):
        for version in ("1.0.0-rc.1", "1.0.0"):
            with self.subTest(version):
                self.set_version(version)
                self.accepts(title=f"chore(release): {version}", branch=f"release/{version}")

    def test_accepts_other_pull_requests(self):
        self.write("main.rs", "code")
        self.commit()
        for described in (
            {"title": "feat(git): add a thing", "branch": "feat/thing"},
            {"title": "feat(git): add a thing", "branch": "feat/thing", "source": "other/atelier"},
            {"title": "feat(git): add a thing", "branch": "feat/thing", "target": "feat/base"},
            {"title": "ci(release): add a thing", "branch": "ci/release"},
            {"title": "--head $(false) `x`", "branch": "-x;$(false)", "source": ""},
        ):
            with self.subTest(described):
                self.accepts(**described)

    def test_accepts_a_pull_request_stacked_on_a_version_pull_request(self):
        version_branch = self.set_version("1.0.0")
        self.write("main.rs", "code")
        self.commit()
        self.accepts(version_branch, title="feat(git): add a thing", branch="feat/thing", target="release/1.0.0")

    def test_rejects_a_version_pull_request_to_another_branch(self):
        self.set_version("1.0.0")
        self.rejects("goes to main, not to 'feat/x'", target="feat/x")

    REVERT = {"title": 'Revert "chore(release): 1.0.0"', "branch": "revert-12-release/1.0.0"}

    def lowers(self, version="0.68.1", locked=None):
        self.first = self.set_version("1.0.0")
        self.set_version(version, locked)

    def test_accepts_a_revert_and_says_that_it_releases_nothing(self):
        for version in ("0.68.1", "1.0.0-rc.2"):
            with self.subTest(version):
                self.lowers(version)
                self.tag(version)
                shown = self.passes(*self.COMMAND, self.first, **self.described(**self.REVERT))
                self.assertIn("releases nothing", shown)

    def test_rejects_a_lowered_version_from_a_release_branch(self):
        self.lowers("0.5.0")
        self.rejects("release/ branches only raise the version", title="chore(release): 0.5.0", branch="release/0.5.0")
        self.rejects("release/ branches only raise the version", title="revert: go back", branch="release/0.5.0")

    def test_rejects_a_lowered_version_that_breaks_a_rule(self):
        self.lowers()
        for message, described in (
            ("the title must not start with 'chore(release):'", {"title": "chore(release): 0.68.1"}),
            ("not a branch of 'other/atelier'", {"source": "other/atelier"}),
            ("not a branch of a deleted repository", {"source": ""}),
            ("goes to main", {"target": "feat/x"}),
        ):
            with self.subTest(described):
                self.rejects(message, **{**self.REVERT, **described})

    def test_rejects_a_lowered_version_with_other_files(self):
        self.write("main.rs", "code")
        self.commit()
        self.lowers()
        self.write("main.rs", "changed")
        self.commit()
        self.rejects("not main.rs", **self.REVERT)

    def test_rejects_a_lowered_version_with_another_lock_file(self):
        self.lowers(locked="1.0.0")
        self.rejects("Cargo.lock has", **self.REVERT)

    def test_rejects_a_version_change_from_another_branch(self):
        self.set_version("1.0.0")
        for branch in (
            "feat/thing", "release", "release/", "release/1.0.1", "release/v1.0.0", "release/1.0.0/x", "release/1.0.0\n",
            "Release/1.0.0", "release/1.0.0;$(false)",
        ):
            with self.subTest(branch):
                self.rejects("the branch must be 'release/1.0.0'", branch=branch)

    def test_rejects_a_release_branch_without_a_new_version(self):
        for branch in ("release/", "release/0.68.1", "release/1.0.0"):
            with self.subTest(branch):
                self.rejects("raise the version or rename the branch", title="docs: fix a typo", branch=branch)

    def test_rejects_a_version_change_from_another_repository(self):
        self.set_version("1.0.0")
        self.rejects("not a branch of 'other/atelier'", source="other/atelier")
        self.rejects("not a branch of a deleted repository", source="")

    def test_rejects_a_version_change_under_another_title(self):
        self.set_version("1.0.0")
        for title in (
            "feat(git): add a thing", "chore(release): 1.0.1", "chore(release): 1.0.0 now", "chore(release): 1.0.0\n",
            "chore(release): $(echo 1.0.0)",
        ):
            with self.subTest(title):
                self.rejects("the title must be", title=title)

    def test_never_prints_a_workflow_command(self):
        def assert_plain(**described):
            done = self.run_script(*self.COMMAND, self.first, **self.described(**described))
            self.assertEqual(done.returncode, 1)
            self.assertIn("stop", done.stderr)
            for line in (done.stdout + done.stderr).splitlines():
                self.assertFalse(line.lstrip().startswith("::") or "##[" in line, line)

        attacks = [f"x{end}{command}" for end in ("\n", "\r", "\r\n  ", "") for command in ("::error::stop", "##[error]stop")]
        for text in attacks:
            with self.subTest(text, version="same"):
                assert_plain(branch=f"release/{text}")
        self.set_version("1.0.0")
        for text in attacks:
            for name in ("title", "branch", "source", "target"):
                with self.subTest(text, name=name):
                    assert_plain(**{name: text})
        self.write("##[error]stop", "code")
        self.commit()
        assert_plain()
        self.set_version("##[error]stop")
        assert_plain()
        self.write("Cargo.toml", 'a = {"##[error]stop" = 1, "##[error]stop" = 1}')
        self.commit()
        done = self.run_script(*self.COMMAND, self.first, **self.described())
        self.assertIn("cannot read Cargo.toml", done.stderr)
        self.assertNotIn("##[", done.stderr)

    def test_rejects_other_files(self):
        self.write("main.rs", "code")
        self.set_version("1.0.0")
        self.rejects("not main.rs")

    def test_rejects_a_version_without_release_notes(self):
        for text in NO_NOTES:
            with self.subTest(text):
                self.write_notes(text)
                self.first = self.commit()
                self.set_version("1.0.0")
                self.rejects("release-notes/1.0.0.md is missing or empty")
                self.write_notes("notes")
                self.set_version("0.68.1")

    def test_rejects_a_version_whose_notes_are_not_a_file(self):
        for kind in self.each_notes_that_are_not_a_file():
            with self.subTest(kind):
                self.first = self.commit()
                self.set_version("1.0.0")
                self.rejects("release-notes/1.0.0.md is not a regular file")
                self.set_version("0.68.1")

    def test_rejects_a_version_whose_notes_are_too_long(self):
        self.write_notes("a" * (MAX_NOTES + 1))
        self.first = self.commit()
        self.set_version("1.0.0")
        self.rejects(f"release-notes/1.0.0.md has {MAX_NOTES + 1} bytes")

    def test_accepts_release_notes_that_main_got_after_the_branch(self):
        self.write_notes(None)
        self.first = self.commit()
        self.git("checkout", "-q", "-b", "release/1.0.0")
        self.set_version("1.0.0")
        self.git("checkout", "-q", "main")
        self.write_notes("notes")
        self.first = self.commit()
        self.git("merge", "-q", "--no-ff", "-m", "merge", "release/1.0.0")
        self.accepts()

    def test_rejects_a_release_title_without_a_new_version(self):
        self.rejects("the version is still 0.68.1", branch="docs/typo")

    def test_rejects_a_bad_format(self):
        self.set_version("1.0.0-beta.1")
        self.rejects("is not a version", title="chore(release): 1.0.0-beta.1", branch="release/1.0.0-beta.1")

    def test_rejects_a_version_that_is_not_higher_than_every_tag(self):
        self.tag("1.0.0-rc.10", self.first)
        for version in ("1.0.0-rc.2", "1.0.0-rc.10"):
            with self.subTest(version):
                self.set_version(version)
                self.rejects("is not higher", title=f"chore(release): {version}", branch=f"release/{version}")

    def test_rejects_a_lock_file_with_another_version(self):
        self.set_version("1.0.0", locked="0.68.1")
        self.rejects("Cargo.lock has")


class Package(ReleaseTest):
    def build(self, target, prints="atelier 0.68.1"):
        binary = self.repo / "target" / target / "release" / "atelier"
        binary.parent.mkdir(parents=True, exist_ok=True)
        binary.write_text(f"#!/bin/sh\nprintf '{prints}\\n'\n")
        binary.chmod(0o755)
        self.passes("package.py", "pack", "--target", target, "--dir", "dist")

    def check(self, target):
        return "package.py", "check", "--target", target, "--dir", "dist"

    def fake_readelf(self, prints):
        (self.bin / "readelf").write_text(f"#!/bin/sh\necho '{prints}'\n")
        (self.bin / "readelf").chmod(0o755)

    def test_packs_the_binary_and_its_notices_without_a_folder(self):
        self.build(MAC)
        self.passes(*self.check(MAC))
        with tarfile.open(self.repo / "dist" / f"atelier-{MAC}.tar.gz") as archive:
            self.assertEqual(archive.getnames(), ["atelier", "LICENSE", "THIRD-PARTY-LICENSES.md"])
            self.assertEqual(archive.getmember("atelier").mode, 0o755)

    def test_rejects_any_other_version_output(self):
        for prints in ("atelier 0.68.0", "atelier 0.68.1 (abc)", "atelier 0.68.1\\nmore"):
            with self.subTest(prints):
                self.build(MAC, prints)
                self.fails("--version on this machine prints", *self.check(MAC))

    def test_rejects_a_linux_binary_that_is_not_static(self):
        self.build(LINUX)
        self.fake_readelf("LOAD")
        self.passes(*self.check(LINUX))
        for prints in ("INTERP /lib/ld-musl-x86_64.so.1", "(NEEDED) libc.so"):
            with self.subTest(prints):
                self.fake_readelf(prints)
                self.fails("not statically linked", *self.check(LINUX))

    def test_rejects_an_archive_with_other_files(self):
        with tarfile.open(self.repo / f"atelier-{MAC}.tar.gz", "w:gz") as archive:
            archive.add(self.repo / "LICENSE", "LICENSE")
        self.fails("holds LICENSE", "package.py", "check", "--target", MAC, "--dir", ".")

    def test_assembles_every_asset(self):
        for target in (MAC, LINUX):
            self.build(target)
        self.passes("package.py", "assemble", "--archives", "dist", "--dir", "all")
        self.assertEqual({f.name for f in (self.repo / "all").iterdir()}, {asset.name for asset in assets()})
        listed = [line.split()[1] for line in (self.repo / "all" / "SHA256SUMS").read_text().splitlines()]
        self.assertEqual(listed, [f"atelier-{LINUX}.tar.gz", f"atelier-{MAC}.tar.gz", "install.sh", "THIRD-PARTY-LICENSES.md"])
        self.assertEqual(self.outputs["attest"].splitlines(), [f"all/{name}" for name in (*listed[:3], "SHA256SUMS")])

    def test_does_not_assemble_without_an_archive(self):
        self.build(MAC)
        self.fails(f"atelier-{LINUX}.tar.gz is missing", "package.py", "assemble", "--archives", "dist", "--dir", "all")


class LinkMap(ReleaseTest):
    """The lines are cut from a map of GNU ld 2.44 for a program that divides 128-bit numbers."""

    DEPS = "target/x86_64-unknown-linux-musl/release/deps"
    OBJECT = "/work/atelier-b9a5.atelier.41db-cgu.0.rcgu.o"
    LIBC = "/rust/lib/self-contained/libc.a(__libc_start_main.lo)"
    BUILTINS = "/rust/lib/libcompiler_builtins-cedb.rlib(compiler_builtins-cedb.compiler_builtins.c3e2-cgu.{}.rcgu.o)"
    NEEDED = ((".text.main", 0x4E1, OBJECT, "main"), (".text.__libc_start_main", 0x34, LIBC, "__libc_start_main"))
    DIVISION = "__udivti3", "__umodti3", "__divti3", "__modti3"

    def section(self, name, size, file, symbol=None, address=0x1000):
        start = f" {name:<15}" if len(name) < 15 else f" {name}\n{'':16}"
        line = f"{start}0x{address:016x} {size:#10x} {file}\n"
        return line + (f"{'':16}0x{address:016x}{'':16}{symbol}\n" if symbol else "")

    def link_map(self, *linked, discarded=(), other="", total=None):
        self.output = self.repo / self.DEPS / "atelier-b9a5"
        self.output.parent.mkdir(parents=True, exist_ok=True)
        self.output.write_text("binary")
        self.write("atelier", "binary")
        total = sum(size for _, size, *_ in linked) + 7 if total is None else total
        return "".join((
            "Archive member included to satisfy reference by file (symbol)\n\n",
            f"{self.BUILTINS.format(1)}\n{'':30}{self.OBJECT} (__udivti3)\n",
            "\nDiscarded input sections\n\n",
            *(self.section(*entry, address=0) for entry in discarded),
            "\nMemory Configuration\n\nName             Origin             Length             Attributes\n",
            "*default*        0x0000000000000000 0xffffffffffffffff\n",
            "\nLinker script and memory map\n\n",
            "LOAD /rust/lib/libcompiler_builtins-cedb.rlib\n",
            "\n.init           0x0000000000000800        0x3\n *(SORT_NONE(.init))\n",
            f"\n.text           0x0000000000001000 {total:#10x}\n *(.text.unlikely .text.*_unlikely .text.unlikely.*)\n",
            *(self.section(*entry) for entry in linked),
            " *fill*         0x0000000000001800        0x7 \n *(.gnu.warning)\n",
            other,
            "\n.comment        0x0000000000000000       0x3d\n *(.comment)\n",
            self.section(".comment", 0x2D, self.BUILTINS.format(1)),
            f"\n/DISCARD/\n *(.note.GNU-stack)\nOUTPUT({self.output} elf64-x86-64)\n",
        ))

    def check(self, text):
        self.write("link.map", text)
        return "link_map.py", "--map", "link.map", "--binary", "atelier"

    def test_accepts_a_binary_without_compiler_builtins(self):
        self.passes(*self.check(self.link_map(*self.NEEDED)))

    def test_accepts_code_that_was_discarded(self):
        unused = [(f".text.{name}", 0x71, self.BUILTINS.format(1), name) for name in self.DIVISION]
        empty = (".text", 0, self.BUILTINS.format(1))
        self.passes(*self.check(self.link_map(*self.NEEDED, empty, discarded=unused)))

    def test_rejects_each_division_function(self):
        for name in self.DIVISION:
            for file in (self.BUILTINS.format(115), self.OBJECT):
                for entry in ((f".text.{name}", 0x71, file, name), (f".text.{name}", 0x71, file), (".text", 0x71, file, name)):
                    with self.subTest(entry):
                        self.fails(name, *self.check(self.link_map(*self.NEEDED, entry)))

    def test_rejects_other_names_of_the_division_code(self):
        libgcc = "/usr/lib/gcc/x86_64-linux-gnu/14/libgcc.a(_udivmodti4.o)"
        for name, *entry in (
            ("__udivti3", ".text.__udivti3.llvm.12", 0x71, self.OBJECT),
            ("u128_div_rem", ".text.u128_div_rem", 0xE7, self.OBJECT),
            ("__udivti3", ".text", 0x71, self.OBJECT, "__udivti3@@V"),
            ("__udivmodti4", ".text", 0x71, libgcc, "__udivmodti4"),
            ("__divmodti4", ".text", 0x71, libgcc, "__divmodti4"),
            ("__udivti3", ".text.my__udivti3_helper", 0x71, self.OBJECT),
            ("u128_div_rem", ".text", 0xE7, self.OBJECT, "<u64 as foo::Int>::u128_div_rem"),
        ):
            with self.subTest(entry):
                self.fails(name, *self.check(self.link_map(*self.NEEDED, entry)))

    def test_rejects_division_code_in_another_section_of_the_binary(self):
        for header in ("mytext          0x0000000000003000", f".text_of_startup\n{'':16}0x0000000000003000"):
            for entry in ((".mytext.__udivti3", 0x71, self.OBJECT), (".mytext", 0x71, self.OBJECT, "__udivti3")):
                with self.subTest((header, entry)):
                    other = f"\n{header}       0x71\n *(.mytext)\n{self.section(*entry, address=0x3000)}"
                    self.fails("__udivti3", *self.check(self.link_map(*self.NEEDED, other=other)))

    def test_accepts_names_in_sections_that_are_not_loaded(self):
        entry = self.section(".debug.__udivti3", 0x71, self.OBJECT, address=0x40)
        other = f"\n.debug          0x0000000000000000       0xb1\n *(.debug)\n{entry}"
        self.passes(*self.check(self.link_map(*self.NEEDED, other=other)))

    def test_accepts_empty_sections_with_a_name_of_the_division_code(self):
        entry = self.section(".data.__udivti3", 0, self.OBJECT, address=0x3000)
        other = f"\n.data           0x0000000000003000       0x10\n *(.data)\n{entry}"
        self.passes(*self.check(self.link_map(*self.NEEDED, (".text.__udivti3", 0, self.OBJECT), other=other)))

    def test_rejects_a_map_without_the_path_of_the_output(self):
        text = self.link_map(*self.NEEDED)
        self.fails("cannot read link.map", *self.check(text.replace(f"OUTPUT({self.output} elf64-x86-64)\n", "")))

    def test_reads_a_map_with_bytes_that_are_not_utf_8(self):
        command = self.check(self.link_map(*self.NEEDED, (".text.name", 0x10, "/work/NAME.o")))
        path = self.repo / "link.map"
        path.write_bytes(path.read_bytes().replace(b"NAME", b"\xff\xfe"))
        self.passes(*command)

    def test_rejects_other_code_of_compiler_builtins(self):
        for entry in (
            (".text.unlikely.memcpy", 0x10, self.BUILTINS.format(7), "memcpy"),
            (".text._ZN17compiler_builtins3int19specialized_div_rem12u128_div_rem17h08f0E", 0xE7, self.OBJECT),
        ):
            with self.subTest(entry):
                self.fails("compiler_builtins", *self.check(self.link_map(*self.NEEDED, entry)))

    def test_rejects_a_map_it_cannot_read(self):
        good = self.link_map(*self.NEEDED)
        lld = "             VMA              LMA     Size Align Out     In      Symbol\n"
        for text in ("", "\n", lld, good[:len(good) // 2], good.replace("Linker script", "Script"), good.replace("0x", "")):
            with self.subTest(text[-60:]):
                self.fails("cannot read link.map", *self.check(text))
        (self.repo / "link.map").unlink()
        self.fails("cannot read link.map", "link_map.py", "--map", "link.map", "--binary", "atelier")

    def test_rejects_a_map_with_lines_it_does_not_understand(self):
        self.fails("cannot read link.map", *self.check(self.link_map(*self.NEEDED, total=0x9999)))

    def test_rejects_a_map_without_the_code_that_must_be_there(self):
        main, libc = self.NEEDED
        for linked, missing in (((libc,), "main"), ((main,), "__libc_start_main"), ((), "main")):
            with self.subTest(missing):
                self.fails(f"does not show {missing}", *self.check(self.link_map(*linked)))

    def test_rejects_a_map_that_shows_the_needed_code_in_another_file(self):
        for name, size, _, symbol in self.NEEDED:
            others = [entry for entry in self.NEEDED if entry[3] != symbol]
            with self.subTest(symbol):
                self.fails(f"does not show {symbol}", *self.check(self.link_map((name, size, "/work/x.o", symbol), *others)))

    def test_rejects_the_map_of_another_binary(self):
        text = self.link_map(*self.NEEDED)
        self.output.write_text("other")
        self.fails("another binary", *self.check(text))
        self.output.unlink()
        self.fails("another binary", *self.check(text))


class Publish(ReleaseTest):
    def setUp(self):
        super().setUp()
        self.sha = self.set_version("1.0.0")
        archives = self.home / "archives"
        archives.mkdir()
        for target in (MAC, LINUX):
            (archives / f"atelier-{target}.tar.gz").write_text(target)
        self.dist = self.home / "dist"
        self.passes("package.py", "assemble", "--archives", archives, "--dir", self.dist)

    def step(self, name, *more, version="1.0.0"):
        return "publish.py", name, "--version", version, "--sha", self.sha, "--repo", REPO, *more

    def draft(self, version="1.0.0"):
        self.passes(*self.step("tag", version=version))
        self.passes(*self.step("draft", "--dir", self.dist, version=version))

    def publish(self, version="1.0.0"):
        return self.step("publish", "--run-sha", RUN_SHA, version=version)

    def uploaded(self, name):
        return self.home / "assets" / "v1.0.0" / name

    def assert_still_a_draft(self):
        self.assertEqual([release["draft"] for release in self.releases()], [True])

    def test_publishes_a_verified_draft_as_latest(self):
        self.draft()
        self.assert_still_a_draft()
        self.passes(*self.publish())
        self.assertEqual(self.releases(), [{"tag_name": "v1.0.0", "draft": False, "prerelease": False, "latest": True}])

    def test_publishes_a_release_candidate_as_a_prerelease(self):
        self.draft("1.0.0-rc.1")
        self.assertEqual(self.releases(), [{"tag_name": "v1.0.0-rc.1", "draft": True, "prerelease": True}])
        self.passes(*self.publish("1.0.0-rc.1"))
        self.assertEqual(self.releases(), [{"tag_name": "v1.0.0-rc.1", "draft": False, "prerelease": True, "latest": False}])

    def test_a_recovered_older_release_is_not_latest(self):
        self.set_releases({"tag_name": "v1.0.1", "draft": False, "prerelease": False})
        self.draft()
        self.passes(*self.publish())
        self.assertFalse(self.releases()[1]["latest"])

    def test_a_published_release_that_is_not_a_version_does_not_count_for_latest(self):
        others = [{"tag_name": tag, "draft": False, "prerelease": False} for tag in ("nightly", "2.0.0", "vnext")]
        self.set_releases(*others)
        self.draft()
        self.passes(*self.publish())
        self.assertTrue(self.releases()[-1]["latest"])

    def test_does_not_choose_between_two_drafts(self):
        self.tag("1.0.0")
        self.set_releases(*[{"tag_name": "v1.0.0", "draft": True, "prerelease": False}] * 2)
        self.fails("v1.0.0 has 2 drafts", *self.step("draft", "--dir", self.dist))
        self.assertEqual(self.writes(), [])

    def test_keeps_a_tag_at_the_same_commit(self):
        self.tag("1.0.0")
        self.passes(*self.step("tag"))
        self.assertEqual(self.writes(), [])

    def test_no_step_accepts_a_tag_at_another_commit(self):
        self.tag("1.0.0", self.first)
        for step in (self.step("tag"), self.step("draft", "--dir", self.dist), self.publish()):
            with self.subTest(step[1]):
                self.fails(f"v1.0.0 is at {self.first}", *step)
        self.assertEqual(self.writes(), [])

    def test_reuses_a_draft_and_replaces_its_assets(self):
        self.draft()
        self.uploaded("install.sh").write_text("old")
        self.draft()
        self.assert_still_a_draft()
        self.passes(*self.publish())

    def test_puts_the_notes_of_the_released_commit_before_the_generated_ones(self):
        self.write_notes("changed later")
        self.commit()
        self.draft()
        self.assertEqual((self.home / "notes.md").read_text(), "notes of 1.0.0\n")
        self.assertIn("--generate-notes", self.writes()[1].split())

    def test_keeps_the_notes_of_a_draft(self):
        self.draft()
        self.draft()
        self.assertEqual(sum(line.startswith("release create") for line in self.writes()), 1)

    def test_makes_no_draft_without_release_notes(self):
        for text in NO_NOTES:
            with self.subTest(text):
                self.write_notes(text)
                self.sha = self.commit()
                self.git("push", "-q", "-f", "origin", f"{self.sha}:refs/tags/v1.0.0")
                self.write_notes("later")
                self.commit()
                self.fails("release-notes/1.0.0.md is missing or empty", *self.step("draft", "--dir", self.dist))
        self.assertEqual(self.writes(), [])

    def test_does_not_publish_without_every_asset(self):
        self.draft()
        for asset in assets():
            with self.subTest(asset.name):
                content = self.uploaded(asset.name).read_bytes()
                self.uploaded(asset.name).unlink()
                self.fails(f"missing ['{asset.name}']", *self.publish())
                self.assert_still_a_draft()
                self.uploaded(asset.name).write_bytes(content)

    def test_does_not_publish_an_unexpected_asset(self):
        self.draft()
        self.uploaded("other.txt").write_text("other")
        self.fails("unexpected ['other.txt']", *self.publish())
        self.assert_still_a_draft()

    def test_does_not_publish_a_file_with_another_hash(self):
        self.draft()
        for asset in assets():
            for text in ("changed", ""):
                with self.subTest(asset.name, text=text):
                    content = self.uploaded(asset.name).read_bytes()
                    self.uploaded(asset.name).write_text(text)
                    self.fails("does not match the files", *self.publish())
                    self.assert_still_a_draft()
                    self.uploaded(asset.name).write_bytes(content)

    def test_does_not_publish_without_every_attestation(self):
        self.draft()
        for asset in assets():
            if asset.attest:
                with self.subTest(asset.name):
                    self.fails("no attestation", *self.publish(), FAKE_GH_UNATTESTED=asset.name)
                    self.assert_still_a_draft()

    def test_does_not_publish_a_reverted_version(self):
        self.draft()
        self.set_version("0.68.1")
        self.rerun_at(self.sha)
        self.fails("1.0.0 was reverted", *self.publish())
        self.assert_still_a_draft()
        self.git("checkout", "-q", "main")
        self.git("reset", "-q", "--hard", self.git("ls-remote", "origin", "refs/heads/main").split()[0])
        self.set_version("1.0.1")
        self.rerun_at(self.sha)
        self.fails("1.0.0 was reverted", *self.publish())
        self.assert_still_a_draft()

    def test_publishes_after_a_higher_version_was_merged(self):
        self.draft()
        self.set_version("1.0.1")
        self.rerun_at(self.sha)
        self.passes(*self.publish())
        self.assertFalse(self.releases()[0]["draft"])

    def test_does_not_publish_when_main_cannot_be_read(self):
        self.draft()
        self.git("push", "-q", "origin", "--delete", "main")
        self.fails("git fetch", *self.publish())
        self.assert_still_a_draft()

    def test_does_not_tag_a_reverted_version(self):
        self.set_version("0.68.1")
        self.rerun_at(self.sha)
        self.fails("1.0.0 was reverted", *self.step("tag"))
        self.assertEqual(self.writes(), [])

    def test_leaves_a_published_release_alone_after_a_revert(self):
        self.tag("1.0.0")
        self.set_releases({"tag_name": "v1.0.0", "draft": False, "prerelease": False})
        self.set_version("0.68.1")
        self.rerun_at(self.sha)
        for step in (self.step("tag"), self.step("draft", "--dir", self.dist), self.publish()):
            self.passes(*step)
        self.assertEqual(self.writes(), [])

    def test_leaves_a_published_release_alone(self):
        self.tag("1.0.0")
        self.set_releases({"tag_name": "v1.0.0", "draft": False, "prerelease": False})
        for step in (self.step("tag"), self.step("draft", "--dir", self.dist), self.publish()):
            self.passes(*step)
        self.assertEqual(self.writes(), [])


if __name__ == "__main__":
    unittest.main()
