import re
import unittest

from dockerhub_readme import FULL_LIMIT, README, ROOT, render

REPO = "itwormz/unifork"
REF = "v1.2.3"
BLOB = f"https://github.com/{REPO}/blob/{REF}/"
RAW = f"https://raw.githubusercontent.com/{REPO}/{REF}/"


class DockerHubReadmeTest(unittest.TestCase):
    def test_relative_links_point_at_the_tag_on_github(self):
        self.assertEqual(
            render("[guide](CONTRIBUTING.md) and [Русский](./README.ru.md)", REPO, REF),
            f"[guide]({BLOB}CONTRIBUTING.md) and [Русский]({BLOB}README.ru.md)",
        )

    def test_images_point_at_their_raw_file(self):
        self.assertEqual(
            render('![map](docs/map.png)\n<img src="assets/logo.svg" width="144">', REPO, REF),
            f'![map]({RAW}docs/map.png)\n<img src="{RAW}assets/logo.svg" width="144">',
        )

    def test_an_anchor_points_into_the_readme_on_github(self):
        self.assertEqual(render("[below](#-docker)", REPO, REF), f"[below]({BLOB}README.md#-docker)")

    def test_absolute_targets_stay(self):
        text = '[a](https://example.com/x.png) [m](mailto:a@example.com) <a href="//cdn.example.com/">'
        self.assertEqual(render(text, REPO, REF), text)

    def test_a_readme_over_the_limit_is_refused(self):
        with self.assertRaises(ValueError):
            render("я" * (FULL_LIMIT // 2 + 1), REPO, REF)

    def test_the_readme_leaves_no_relative_target(self):
        full = render((ROOT / README).read_text(encoding="utf-8"), REPO, REF)
        targets = re.findall(r'(?:\]\(|\b(?:src|href)=")([^)"\s]+)', full)
        self.assertTrue(targets)
        for target in targets:
            self.assertRegex(target, r"^(https://|mailto:)", target)


if __name__ == "__main__":
    unittest.main()
