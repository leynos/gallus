package gallus.oracle;

import com.galenframework.page.PageElement;
import com.galenframework.page.Rect;
import com.galenframework.page.selenium.SeleniumPage;
import com.galenframework.specs.Spec;
import com.galenframework.specs.page.Locator;
import com.galenframework.specs.page.PageSpec;
import com.galenframework.speclang2.specs.SpecReader;
import com.galenframework.validation.PageValidation;
import com.galenframework.validation.ValidationResult;

import org.openqa.selenium.By;
import org.openqa.selenium.Capabilities;
import org.openqa.selenium.Dimension;
import org.openqa.selenium.JavascriptExecutor;
import org.openqa.selenium.Point;
import org.openqa.selenium.WebDriver;
import org.openqa.selenium.chrome.ChromeDriver;
import org.openqa.selenium.chrome.ChromeOptions;
import org.openqa.selenium.support.ui.ExpectedConditions;
import org.openqa.selenium.support.ui.WebDriverWait;

import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.concurrent.TimeUnit;

/**
 * Reads one real page through the pinned Galen/Selenium page reader.
 *
 * <p>The probe creates a private Chrome session, establishes the requested
 * viewport before navigation, waits for the readiness marker and two stable
 * animation frames, then lets Galen select the object and validate the
 * specification. It records the selected object, displayed state, Galen's
 * integer rectangle, the browser's raw subpixel rectangle, the observed
 * viewport, and Galen's structured verdict. A viewport or scroll mismatch is an
 * execution failure, not a layout verdict.
 */
final class RealPageProbe {

    private static final String RAW_RECT_SCRIPT =
            "var element = document.querySelector(arguments[0]);"
            + "var rect = element.getBoundingClientRect();"
            + "return [rect.left, rect.top, rect.width, rect.height];";
    private static final String VIEWPORT_SCRIPT =
            "return [window.innerWidth, window.innerHeight, window.devicePixelRatio,"
            + " window.scrollX, window.scrollY,"
            + " document.documentElement.clientWidth,"
            + " document.documentElement.clientHeight];";
    private static final String TWO_FRAMES_SCRIPT =
            "var done = arguments[arguments.length - 1];"
            + "var element = document.querySelector(arguments[0]);"
            + "function frame() { return new Promise(function (resolve) {"
            + " requestAnimationFrame(resolve); }); }"
            + "frame().then(frame).then(function () {"
            + " var rect = element.getBoundingClientRect();"
            + " done([rect.left, rect.top, rect.width, rect.height]);"
            + "}).catch(function (error) { done(null); });";

    private RealPageProbe() {
    }

    /** Thrown when the page cannot supply a valid measurement. */
    static final class ProbeFailure extends RuntimeException {
        private static final long serialVersionUID = 1L;

        ProbeFailure(String detail) {
            super(detail);
        }

        ProbeFailure(String detail, Throwable cause) {
            super(detail, cause);
        }
    }

    static Map<String, Object> run(RealPageRequest request) {
        request.validate();
        System.setProperty("webdriver.chrome.driver", request.chromeDriver);
        ChromeOptions options = new ChromeOptions();
        options.setBinary(request.chromeBinary);
        List<String> arguments = new ArrayList<>();
        arguments.add("--headless");
        arguments.add("--disable-gpu");
        arguments.add("--disable-dev-shm-usage");
        arguments.add("--no-first-run");
        arguments.add("--no-default-browser-check");
        arguments.add("--force-device-scale-factor=" + request.viewport.dpr);
        arguments.add("--window-size=" + request.viewport.width + "," + request.viewport.height);
        options.addArguments(arguments);

        WebDriver driver = null;
        Map<String, Object> response = null;
        RuntimeException failure = null;
        try {
            driver = new ChromeDriver(options);
            establishViewport(driver, request.viewport);
            driver.get(request.url);
            waitForReady(driver, request.readySelector, request.deadlineMillis);
            Map<String, Object> readiness = new LinkedHashMap<>();
            readiness.put("observed", true);
            readiness.put("selector", request.readySelector);
            awaitStableGeometry(driver, request.objectSelector);
            Map<String, Object> viewport = verifyViewport(driver, request.viewport);
            response = new LinkedHashMap<>();
            response.put("protocol", RealPageRequest.PROTOCOL);
            response.put("browser", browserIdentity(driver));
            response.put("runtime", runtimeIdentity());
            response.put("requested_viewport", requestedViewport(request.viewport));
            response.put("observed_viewport", viewport);
            response.put("readiness", readiness);
            response.putAll(measure(driver, request));
        } catch (ProbeFailure problem) {
            failure = problem;
        } catch (RuntimeException problem) {
            failure = new ProbeFailure("real-page probe failed: " + problem, problem);
        } finally {
            if (driver != null) {
                try {
                    driver.quit();
                } catch (RuntimeException quitFailure) {
                    if (failure != null) {
                        failure.addSuppressed(quitFailure);
                    } else {
                        failure = new ProbeFailure(
                                "driver.quit() failed: " + quitFailure, quitFailure);
                    }
                }
            }
        }
        if (failure != null) {
            throw failure;
        }
        return response;
    }

    private static void establishViewport(WebDriver driver, RealPageRequest.Viewport viewport) {
        driver.manage().window().setPosition(new Point(0, 0));
        // Chrome reports the outer window, which includes browser chrome even
        // in headless mode. Adjust by the observed difference until the layout
        // viewport, not the outer window, equals the request.
        int outerWidth = viewport.width;
        int outerHeight = viewport.height;
        for (int attempt = 0; attempt < 5; attempt++) {
            driver.manage().window().setSize(new Dimension(outerWidth, outerHeight));
            List<Number> values = viewportValues(driver);
            int innerWidth = values.get(0).intValue();
            int innerHeight = values.get(1).intValue();
            if (innerWidth == viewport.width && innerHeight == viewport.height) {
                return;
            }
            outerWidth += viewport.width - innerWidth;
            outerHeight += viewport.height - innerHeight;
        }
        List<Number> values = viewportValues(driver);
        throw new ProbeFailure(String.format(
                "cannot establish a %dx%d layout viewport; the outer window settled at %dx%d",
                viewport.width, viewport.height,
                values.get(0).intValue(), values.get(1).intValue()));
    }

    private static void waitForReady(WebDriver driver, String readySelector, long deadlineMillis) {
        long seconds = Math.max(1L, deadlineMillis / 1000L);
        try {
            new WebDriverWait(driver, seconds)
                    .until(ExpectedConditions.visibilityOfElementLocated(By.cssSelector(readySelector)));
        } catch (RuntimeException failure) {
            throw new ProbeFailure("readiness marker was not visible within " + seconds + "s", failure);
        }
    }

    @SuppressWarnings("unchecked")
    private static void awaitStableGeometry(WebDriver driver, String selector) {
        driver.manage().timeouts().setScriptTimeout(10, TimeUnit.SECONDS);
        List<Number> previous = null;
        for (int attempt = 0; attempt < 10; attempt++) {
            Object result = ((JavascriptExecutor) driver).executeAsyncScript(TWO_FRAMES_SCRIPT, selector);
            if (!(result instanceof List<?>)) {
                throw new ProbeFailure("the page did not expose a rectangle for " + selector);
            }
            List<Number> current = (List<Number>) result;
            if (previous != null && sameRect(previous, current)) {
                return;
            }
            previous = current;
            sleepBriefly();
        }
        throw new ProbeFailure("geometry did not stabilise across two frames for " + selector);
    }

    private static boolean sameRect(List<Number> left, List<Number> right) {
        if (left.size() != right.size()) {
            return false;
        }
        for (int index = 0; index < left.size(); index++) {
            if (Double.compare(left.get(index).doubleValue(), right.get(index).doubleValue()) != 0) {
                return false;
            }
        }
        return true;
    }

    private static void sleepBriefly() {
        try {
            Thread.sleep(50);
        } catch (InterruptedException interrupted) {
            Thread.currentThread().interrupt();
            throw new ProbeFailure("interrupted while waiting for stable geometry");
        }
    }

    private static Map<String, Object> verifyViewport(WebDriver driver, RealPageRequest.Viewport requested) {
        ViewportReading observed = readViewport(driver);
        if (!matchesViewport(observed, requested)) {
            throw new ProbeFailure(String.format(
                    "observed viewport %dx%d at DPR %s with scroll (%s, %s) does not match the"
                    + " requested %dx%d at DPR %s with zero scroll",
                    observed.width, observed.height, observed.dpr,
                    observed.scrollX, observed.scrollY,
                    requested.width, requested.height, requested.dpr));
        }
        Map<String, Object> response = new LinkedHashMap<>();
        response.put("width", observed.width);
        response.put("height", observed.height);
        response.put("dpr", observed.dpr);
        response.put("scroll_x", observed.scrollX);
        response.put("scroll_y", observed.scrollY);
        response.put("client_width", observed.clientWidth);
        response.put("client_height", observed.clientHeight);
        return response;
    }

    private static ViewportReading readViewport(WebDriver driver) {
        List<Number> values = viewportValues(driver);
        return new ViewportReading(
                values.get(0).intValue(), values.get(1).intValue(),
                values.get(2).doubleValue(), values.get(3).doubleValue(),
                values.get(4).doubleValue(), values.get(5).intValue(),
                values.get(6).intValue());
    }

    private static boolean matchesViewport(
            ViewportReading observed, RealPageRequest.Viewport requested) {
        if (observed.width != requested.width) {
            return false;
        }
        if (observed.height != requested.height) {
            return false;
        }
        if (!(Math.abs(observed.dpr - requested.dpr) <= 1.0e-9)) {
            return false;
        }
        if (observed.scrollX != 0.0) {
            return false;
        }
        return observed.scrollY == 0.0;
    }

    private record ViewportReading(
            int width, int height, double dpr, double scrollX, double scrollY,
            int clientWidth, int clientHeight) {
    }

    @SuppressWarnings("unchecked")
    private static List<Number> viewportValues(WebDriver driver) {
        Object result = ((JavascriptExecutor) driver).executeScript(VIEWPORT_SCRIPT);
        if (!(result instanceof List<?>)) {
            throw new ProbeFailure("the page did not expose its viewport");
        }
        return (List<Number>) result;
    }

    private static Map<String, Object> requestedViewport(RealPageRequest.Viewport viewport) {
        Map<String, Object> requested = new LinkedHashMap<>();
        requested.put("width", viewport.width);
        requested.put("height", viewport.height);
        requested.put("dpr", viewport.dpr);
        return requested;
    }

    private static Map<String, Object> browserIdentity(WebDriver driver) {
        Capabilities capabilities = ((ChromeDriver) driver).getCapabilities();
        Map<String, Object> browser = new LinkedHashMap<>();
        browser.put("name", capabilities.getBrowserName());
        browser.put("version", capabilities.getVersion());
        Object chrome = capabilities.getCapability("chrome");
        if (chrome instanceof Map<?, ?> chromeMap) {
            Object driverVersion = chromeMap.get("chromedriverVersion");
            browser.put("driver_version", driverVersion == null ? null : driverVersion.toString());
        }
        return browser;
    }

    private static Map<String, Object> runtimeIdentity() {
        Map<String, Object> runtime = new LinkedHashMap<>();
        runtime.put("java_version", System.getProperty("java.version"));
        runtime.put("os_name", System.getProperty("os.name"));
        runtime.put("os_version", System.getProperty("os.version"));
        runtime.put("os_arch", System.getProperty("os.arch"));
        return runtime;
    }

    private static Map<String, Object> measure(WebDriver driver, RealPageRequest request) {
        SeleniumPage page = new SeleniumPage(driver);
        Locator locator = Locator.css(request.objectSelector);
        PageSpec pageSpec = new PageSpec();
        pageSpec.addObject(request.objectName, locator);

        int selectionCount = page.getObjectCount(locator);
        if (selectionCount != 1) {
            throw new ProbeFailure("selector " + request.objectSelector + " matched "
                    + selectionCount + " elements; exactly one is required");
        }

        PageElement element = page.getObject(request.objectName, locator);
        Rect area = element.getArea();
        List<Number> raw = rawRect(driver, request.objectSelector);

        Map<String, Object> object = new LinkedHashMap<>();
        object.put("name", request.objectName);
        object.put("selector", request.objectSelector);
        object.put("present", element.isPresent());
        object.put("displayed", element.isVisible());
        object.put("selection_count", selectionCount);
        object.put("galen_rect", rect(area));
        object.put("raw_rect", rawRect(raw));

        Spec spec = new SpecReader().read(request.spec);
        PageValidation validation = new PageValidation(null, page, pageSpec, null, null);
        ValidationResult result = validation.check(request.objectName, spec);

        Map<String, Object> response = new LinkedHashMap<>();
        response.put("object", object);
        response.put("verdict", verdict(result));
        return response;
    }

    @SuppressWarnings("unchecked")
    private static List<Number> rawRect(WebDriver driver, String selector) {
        Object result = ((JavascriptExecutor) driver).executeScript(RAW_RECT_SCRIPT, selector);
        if (!(result instanceof List<?>)) {
            throw new ProbeFailure("the page did not expose a rectangle for " + selector);
        }
        return (List<Number>) result;
    }

    private static Map<String, Object> rect(Rect area) {
        Map<String, Object> rect = new LinkedHashMap<>();
        rect.put("left", area.getLeft());
        rect.put("top", area.getTop());
        rect.put("width", area.getWidth());
        rect.put("height", area.getHeight());
        return rect;
    }

    private static Map<String, Object> rawRect(List<Number> values) {
        Map<String, Object> rect = new LinkedHashMap<>();
        rect.put("left", values.get(0).doubleValue());
        rect.put("top", values.get(1).doubleValue());
        rect.put("width", values.get(2).doubleValue());
        rect.put("height", values.get(3).doubleValue());
        return rect;
    }

    private static Map<String, Object> verdict(ValidationResult result) {
        Map<String, Object> verdict = new LinkedHashMap<>();
        if (result.getError() == null) {
            verdict.put("kind", "passed");
            verdict.put("messages", new ArrayList<>());
            return verdict;
        }
        List<String> messages = result.getError().getMessages() == null
                ? new ArrayList<>()
                : new ArrayList<>(result.getError().getMessages());
        verdict.put("kind", "failed");
        verdict.put("reason", Validator.reason(messages));
        verdict.put("messages", messages);
        return verdict;
    }
}
