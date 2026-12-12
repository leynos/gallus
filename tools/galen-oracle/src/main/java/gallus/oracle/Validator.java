package gallus.oracle;

import com.galenframework.page.Page;
import com.galenframework.specs.Spec;
import com.galenframework.specs.page.Locator;
import com.galenframework.specs.page.PageSpec;
import com.galenframework.speclang2.pagespec.PageSpecReader;
import com.galenframework.speclang2.pagespec.SectionFilter;
import com.galenframework.speclang2.specs.SpecReader;
import com.galenframework.validation.PageValidation;
import com.galenframework.validation.ValidationResult;

import java.io.ByteArrayInputStream;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.Properties;

/**
 * Answers syntax and validation queries from the pinned Galen build.
 *
 * <p>Parses a specification with Galen's own readers and runs its validators
 * against the {@link Observations} page double. Normalized structures come from
 * {@link Normalizer}; failures other than syntax errors are reported as case
 * failures by {@link Main}.
 */
public final class Validator {

    private Validator() {
    }

    /** Answers a syntax query. */
    public static Map<String, Object> syntax(Protocol.Query query) throws Exception {
        if ("line".equals(query.mode)) {
            Spec spec = new SpecReader().read(required(query.source, "source"));
            return Protocol.object("kind", "accepted",
                    "structure", Normalizer.line(spec));
        }
        if ("page".equals(query.mode)) {
            PageSpec pageSpec = readPage(required(query.source, "source"));
            return Protocol.object("kind", "accepted",
                    "structure", Normalizer.page(pageSpec));
        }
        throw new Observations.Unsupported("unknown syntax mode: " + query.mode);
    }

    private static PageSpec readPage(String source) throws Exception {
        byte[] bytes = source.getBytes(StandardCharsets.UTF_8);
        Page page = Observations.page(null);
        return new PageSpecReader().read(
                new ByteArrayInputStream(bytes),
                "inline.gspec",
                "/",
                page,
                new SectionFilter(),
                new Properties(),
                null,
                null);
    }

    /** Answers a validation query. */
    public static Map<String, Object> validation(Protocol.Query query) {
        String specText = required(query.spec, "spec");
        String object = required(query.object, "object");
        if (query.observation == null) {
            throw new Observations.Unsupported("validation query has no observation");
        }
        Spec spec = new SpecReader().read(specText);
        PageSpec pageSpec = new PageSpec();
        pageSpec.addObject(object, Locator.css("#gallus-object"));
        Page page = Observations.page(query.observation);
        ValidationResult result = new PageValidation(null, page, pageSpec, null, null)
                .check(object, spec);
        if (result.getError() == null) {
            return Protocol.object("kind", "passed");
        }
        List<String> messages = result.getError().getMessages() == null
                ? new ArrayList<>()
                : new ArrayList<>(result.getError().getMessages());
        return Protocol.object(
                "kind", "failed",
                "reason", reason(messages),
                "messages", messages);
    }

    /** Classifies Galen's failure messages for the shared result algebra. */
    static String reason(List<String> messages) {
        String joined = String.join(" ", messages);
        if (joined.contains("is absent on page")) {
            return "absent";
        }
        if (joined.contains("is not visible on page")) {
            return "not_visible";
        }
        if (isRangeMismatch(joined)) {
            return "out_of_range";
        }
        return "other";
    }

    private static boolean isRangeMismatch(String joined) {
        return joined.contains("which is not in range of") || isPlacementMismatch(joined);
    }

    private static boolean isPlacementMismatch(String joined) {
        return joined.contains("it should be") || joined.contains("instead of");
    }

    private static String required(String value, String field) {
        if (value == null) {
            throw new Observations.Unsupported("query has no " + field);
        }
        return value;
    }
}