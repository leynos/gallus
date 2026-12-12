package gallus.oracle;

import com.fasterxml.jackson.databind.ObjectMapper;

import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.LinkedHashMap;
import java.util.Map;

/**
 * Entry point for one real-page measurement.
 *
 * <p>The adapter is a development-only oracle: it drives a private Chrome
 * session through the pinned Selenium build and asks Galen's page reader and
 * validator about the served page. The response is written only after I/O has
 * been released, so a partial measurement never reads as a verdict. A failure
 * writes an error document and exits non-zero; the Rust harness treats either
 * as no evidence.
 */
public final class RealPageMain {

    private static final int EXIT_USAGE = 2;
    private static final int EXIT_PROBE = 3;
    private static final int EXIT_WRITE = 4;
    private static final long WATCHDOG_MARGIN_MILLIS = 5_000L;

    private RealPageMain() {
    }

    public static void main(String[] args) {
        if (args.length != 2) {
            System.err.println("usage: RealPageMain <request-file> <response-file>");
            System.exit(EXIT_USAGE);
        }
        Path requestPath = Path.of(args[0]);
        Path responsePath = Path.of(args[1]);
        RealPageRequest request;
        try {
            byte[] bytes = Files.readAllBytes(requestPath);
            request = new ObjectMapper().readValue(bytes, RealPageRequest.class);
            request.validate();
        } catch (Exception error) {
            System.err.println("cannot read request: " + error);
            System.exit(EXIT_USAGE);
            return;
        }
        startWatchdog(request.deadlineMillis);
        Map<String, Object> response;
        try {
            response = RealPageProbe.run(request);
        } catch (RealPageProbe.ProbeFailure failure) {
            write(responsePath, error("probe_failure", failure.getMessage()));
            System.exit(EXIT_PROBE);
            return;
        } catch (RuntimeException failure) {
            write(responsePath, error("unexpected_failure", failure.toString()));
            System.exit(EXIT_PROBE);
            return;
        }
        if (!write(responsePath, response)) {
            System.exit(EXIT_WRITE);
            return;
        }
        System.exit(0);
    }

    private static void startWatchdog(long deadlineMillis) {
        long waitMillis = Math.max(1L, deadlineMillis + WATCHDOG_MARGIN_MILLIS);
        Thread watchdog = new Thread(() -> {
            try {
                Thread.sleep(waitMillis);
            } catch (InterruptedException interrupted) {
                return;
            }
            Runtime.getRuntime().halt(EXIT_PROBE);
        }, "gallus-real-page-watchdog");
        watchdog.setDaemon(true);
        watchdog.start();
    }

    private static Map<String, Object> error(String kind, String detail) {
        Map<String, Object> document = new LinkedHashMap<>();
        document.put("protocol", RealPageRequest.PROTOCOL);
        document.put("kind", "error");
        document.put("error", kind);
        document.put("detail", detail == null ? "" : detail);
        return document;
    }

    private static boolean write(Path path, Map<String, Object> document) {
        try {
            String text = new ObjectMapper().writeValueAsString(document);
            Files.writeString(path, text + "\n", StandardCharsets.UTF_8);
            return true;
        } catch (Exception error) {
            System.err.println("cannot write response: " + error);
            return false;
        }
    }
}
