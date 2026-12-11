package gallus.oracle;

import com.fasterxml.jackson.databind.ObjectMapper;

import java.io.BufferedWriter;
import java.io.Closeable;
import java.io.IOException;
import java.nio.charset.Charset;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.time.ZoneId;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;

/**
 * Wire request and JSON Lines response for the oracle adapter.
 *
 * <p>{@link Main} reads a {@link Request} and writes through {@link Writer};
 * {@link Validator} and {@link Normalizer} build the answer maps. The Rust
 * harness parses the same documents in {@code tests/conformance/classify.rs}.
 */
public final class Protocol {

    public static final String VERSION = "gallus.oracle-protocol/1";
    public static final String GALEN_VERSION = "2.4.4";
    public static final long DEFAULT_DEADLINE_MILLIS = 45_000L;

    private Protocol() {
    }

    /** The request document. */
    public static final class Request {
        public String protocol;
        public long deadlineMillis = DEFAULT_DEADLINE_MILLIS;
        public List<Entry> queries = new ArrayList<>();
    }

    /** One identified query. */
    public static final class Entry {
        public String id;
        public Query query;
    }

    /** One query, carrying the fields of whichever kind it is. */
    public static final class Query {
        public String kind;
        public String mode;
        public String source;
        public String spec;
        public String object;
        public Observation observation;
    }

    /** The page double's view of one object. */
    public static final class Observation {
        public boolean present;
        public boolean displayed;
        public Area area;
    }

    /** One object's area in whole CSS pixels. */
    public static final class Area {
        public long left;
        public long top;
        public long width;
        public long height;
    }

    /** The enforced and informational runtime identity written in the header. */
    public record RuntimeInfo(int javaFeature, String javaVersion, String javaVendor,
                              Locale locale, ZoneId timeZone, Charset encoding) {
    }

    /** Reads a request document. */
    public static Request read(Path path) throws IOException {
        byte[] bytes = Files.readAllBytes(path);
        return new ObjectMapper().readValue(bytes, Request.class);
    }

    /** Writes the JSON Lines response, flushing after every line. */
    public static final class Writer implements Closeable {
        private final ObjectMapper mapper = new ObjectMapper();
        private final BufferedWriter out;

        public Writer(Path path) throws IOException {
            this.out = Files.newBufferedWriter(path, StandardCharsets.UTF_8);
        }

        public void header(Map<String, String> properties, RuntimeInfo runtime)
                throws IOException {
            Map<String, Object> header = new LinkedHashMap<>();
            header.put("type", "header");
            header.put("protocol", VERSION);
            header.put("galen_version", GALEN_VERSION);
            header.put("java_feature", runtime.javaFeature());
            header.put("java_version", runtime.javaVersion());
            header.put("java_vendor", runtime.javaVendor());
            header.put("properties", properties);
            header.put("locale", runtime.locale().toString());
            header.put("time_zone", runtime.timeZone().getId());
            header.put("encoding", runtime.encoding().name());
            header.put("section_filter", "");
            line(header);
        }

        public void started(String id) throws IOException {
            Map<String, Object> event = new LinkedHashMap<>();
            event.put("type", "started");
            event.put("id", id);
            line(event);
        }

        public void answer(String id, Map<String, Object> answer) throws IOException {
            Map<String, Object> event = new LinkedHashMap<>();
            event.put("type", "answer");
            event.put("id", id);
            event.put("answer", answer);
            line(event);
        }

        public void done() throws IOException {
            Map<String, Object> event = new LinkedHashMap<>();
            event.put("type", "done");
            line(event);
        }

        private void line(Object value) throws IOException {
            out.write(mapper.writeValueAsString(value));
            out.write('\n');
            out.flush();
        }

        @Override
        public void close() throws IOException {
            out.close();
        }
    }

    /** Builds an insertion-ordered JSON object. */
    public static Map<String, Object> object(Object... keysAndValues) {
        if (keysAndValues.length % 2 != 0) {
            throw new IllegalArgumentException("object needs key/value pairs");
        }
        Map<String, Object> map = new LinkedHashMap<>();
        for (int index = 0; index < keysAndValues.length; index += 2) {
            map.put((String) keysAndValues[index], keysAndValues[index + 1]);
        }
        return map;
    }

    /** A case-level failure answer. */
    public static Map<String, Object> caseFailure(String kind, String detail) {
        return object("kind", kind, "detail", detail);
    }

    /** A syntax rejection answer. */
    public static Map<String, Object> rejected(Integer line, String message) {
        return object("kind", "rejected",
                "diagnostic", object("line", line, "message", message));
    }
}