# Chrome for Testing pin

`make width-tools` downloads the pinned Chrome for Testing browser and its
matching ChromeDriver into the ignored `target/chrome-for-testing/<version>/`
directory. `make width-reference` depends on that target, so the real-page
reference lane never drives an ambient browser or driver.

The pin is [Chrome for Testing 159.0.8154.6][release], which is the same
release the host's Playwright cache records as `chromium-1255`. Only the
`linux64` archives are provisioned; this repository's host lanes are declared
for that platform. `SHA256SUMS` records the exact archives:

```plaintext
https://storage.googleapis.com/chrome-for-testing-public/159.0.8154.6/linux64/chrome-linux64.zip
https://storage.googleapis.com/chrome-for-testing-public/159.0.8154.6/linux64/chromedriver-linux64.zip
```

The browser and driver versions must match exactly. A changed release is a
reviewed change to this directory, `tools/chrome-for-testing/SHA256SUMS`, and
the `CHROME_FOR_TESTING_VERSION` Make variable in the same commit.

[release]: https://googlechromelabs.github.io/chrome-for-testing/
