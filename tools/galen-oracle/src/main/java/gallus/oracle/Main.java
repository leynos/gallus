package gallus.oracle;

import com.galenframework.config.GalenConfig;
import com.galenframework.config.GalenProperty;
import com.galenframework.parser.SyntaxException;

import java.nio.charset.Charset;
import java.nio.file.Path;
import java.util.LinkedHashMap;
import java.util.Locale;
import java.util.Map;
import java.util.TimeZone;

/**
 * Entry point for one oracle batch.
 *
 * <p>Reads the request, enforces the protocol, writes the header and one answer
 * per query through {@link Protocol.Writer}. JSON Lines reports per-query
 * failures; request-reading and response-writing failures go to standard error
 * and may exit without a JSON failure record. A non-zero exit means the harness
 * could not obtain answers at all.
 */
public final class Main {

    private static final int EXIT_USAGE = 2;
    private static final int EXIT_PROTOCOL = 3;
    private static final int EXIT_DEADLINE = 124;
    private static final int WATCHDOG_MARGIN_MILLIS = 5_000;
    private static final int MAX_DETAIL = 2_000;

    private Main() {
    }

    public static void main(String[] args) {
        if (args.length != 2) {
            System.err.println("usage: Main <request-file> <response-file>");
            System.exit(EXIT_USAGE);
        }
        Path requestPath = Path.of(args[0]);
        Path responsePath = Path.of(args[1]);
        Protocol.Request request;
        try {
            request = Protocol.read(requestPath);
        } catch (Exception error) {
            System.err.println("cannot read request: " + describe(error));
            System.exit(EXIT_USAGE);
            return;
        }
        if (!Protocol.VERSION.equals(request.protocol)) {
            System.err.println("unsupported protocol: " + request.protocol);
            System.exit(EXIT_PROTOCOL);
            return;
        }
        startWatchdog(request.deadlineMillis);
        try (Protocol.Writer writer = new Protocol.Writer(responsePath)) {
            writer.header(effectiveProperties(), new Protocol.RuntimeInfo(
                    Runtime.version().feature(),
                    System.getProperty("java.version"),
                    System.getProperty("java.vendor"),
                    Locale.getDefault(),
                    TimeZone.getDefault().toZoneId(),
                    Charset.defaultCharset()));
            for (Protocol.Entry entry : request.queries) {
                writer.started(entry.id);
                writer.answer(entry.id, answer(entry.query));
            }
            writer.done();
        } catch (Exception error) {
            System.err.println("cannot write response: " + describe(error));
            System.exit(EXIT_USAGE);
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
            Runtime.getRuntime().halt(EXIT_DEADLINE);
        }, "gallus-oracle-watchdog");
        watchdog.setDaemon(true);
        watchdog.start();
    }

    private static Map<String, String> effectiveProperties() {
        GalenConfig config = GalenConfig.getConfig();
        // Explicit writes override any ambient galen.config that survived the
        // fresh run directory, and the echoed values prove what was effective.
        config.setProperty(GalenProperty.GALEN_RANGE_APPROXIMATION, "2");
        config.setProperty(GalenProperty.SPEC_GLOBAL_VISIBILITY_CHECK, "true");
        Map<String, String> properties = new LinkedHashMap<>();
        properties.put(GalenProperty.GALEN_RANGE_APPROXIMATION.toString(),
                config.readProperty(GalenProperty.GALEN_RANGE_APPROXIMATION));
        properties.put(GalenProperty.SPEC_GLOBAL_VISIBILITY_CHECK.toString(),
                config.readProperty(GalenProperty.SPEC_GLOBAL_VISIBILITY_CHECK));
        return properties;
    }

    private static Map<String, Object> answer(Protocol.Query query) {
        try {
            if ("syntax".equals(query.kind)) {
                return Validator.syntax(query);
            }
            if ("validate".equals(query.kind)) {
                return Validator.validation(query);
            }
            throw new Observations.Unsupported("unknown query kind: " + query.kind);
        } catch (SyntaxException rejected) {
            return Protocol.rejected(line(rejected), rejected.getMessage());
        } catch (Observations.Unsupported unsupported) {
            return Protocol.caseFailure("unsupported_operation", unsupported.getMessage());
        } catch (Exception error) {
            return Protocol.caseFailure("oracle_exception", describe(error));
        }
    }

    private static Integer line(SyntaxException exception) {
        return exception.getPlace() == null ? null : exception.getPlace().getLineNumber();
    }

    private static String describe(Throwable error) {
        String message = error.getClass().getSimpleName();
        if (error.getMessage() != null) {
            message = message + ": " + error.getMessage();
        }
        if (message.length() <= MAX_DETAIL) {
            return message;
        }
        return message.substring(0, MAX_DETAIL);
    }
}