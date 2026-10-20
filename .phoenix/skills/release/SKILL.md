---
name: release
description: Cut a release: tag, publish the notes and verify the result
---

# Cutting a release

Follow the documented procedure in order.

1. Confirm the working tree is clean.
2. Determine the next version from the changelog.
3. Create the release branch.
4. Update the changelog with the changes since the last tag.
5. Run the test suite.
6. Merge the branch into the main branch.
7. Tag the merge commit with the version.
8. Push the branch and the tag.
9. Publish the release notes.
10. Verify the published release.
