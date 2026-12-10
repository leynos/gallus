package gallus.oracle;

import com.galenframework.specs.Range;
import com.galenframework.specs.RangeValue;
import com.galenframework.specs.Spec;
import com.galenframework.specs.SpecHeight;
import com.galenframework.specs.SpecRange;
import com.galenframework.specs.SpecVisible;
import com.galenframework.specs.SpecWidth;
import com.galenframework.specs.page.Locator;
import com.galenframework.specs.page.ObjectSpecs;
import com.galenframework.specs.page.PageSection;
import com.galenframework.specs.page.PageSpec;

import java.util.ArrayList;
import java.util.Comparator;
import java.util.List;
import java.util.Map;

/**
 * Projects Galen's parsed objects into the normalized comparison schema.
 *
 * <p>{@link Validator} parses questions; this class turns the resulting specs,
 * ranges, locators, and page sections into the maps {@link Protocol} writes.
 * Unsupported constructs throw {@link Observations.Unsupported} so the harness
 * records a harness outcome rather than an answer.
 */
public final class Normalizer {

    private Normalizer() {
    }

    /** Normalizes one specification line. */
    public static Map<String, Object> line(Spec spec) {
        if (spec instanceof SpecVisible) {
            return Protocol.object("kind", "visible");
        }
        if (spec instanceof SpecWidth || spec instanceof SpecHeight) {
            String kind = spec instanceof SpecWidth ? "width" : "height";
            return dimension(kind, ((SpecRange) spec).getRange(), spec.getOriginalText());
        }
        throw new Observations.Unsupported(
                "specification kind is not modelled: " + spec.getClass().getSimpleName());
    }

    private static Map<String, Object> dimension(String kind, Range range, String originalText) {
        if (range.isPercentage()) {
            throw new Observations.Unsupported("percentage ranges are not modelled");
        }
        String form = form(range, originalText);
        Map<String, Object> structure = Protocol.object(
                "kind", kind,
                "form", form,
                "unit", "css_px",
                "lower", bound(range.getFrom(), lowerInclusive(range)),
                "upper", bound(range.getTo(), upperInclusive(range)));
        return structure;
    }

    private static String form(Range range, String originalText) {
        if (isApproximate(originalText)) {
            return "approximate";
        }
        return formName(range.getRangeType());
    }

    private static String formName(Range.RangeType type) {
        return switch (type) {
            case EXACT -> "exact";
            case BETWEEN -> "between";
            case GREATER_THAN -> "greater_than";
            case GREATER_THAN_OR_EQUALS -> "greater_than_or_equals";
            case LESS_THAN -> "less_than";
            case LESS_THAN_OR_EQUALS -> "less_than_or_equals";
            default -> throw new Observations.Unsupported("unknown range type: " + type);
        };
    }

    private static boolean isApproximate(String originalText) {
        if (originalText == null) {
            return false;
        }
        String[] parts = originalText.trim().split("\\s+", 2);
        return parts.length > 1 && parts[1].startsWith("~");
    }

    private static boolean lowerInclusive(Range range) {
        Range.RangeType type = range.getRangeType();
        return type == Range.RangeType.BETWEEN
                || type == Range.RangeType.EXACT
                || type == Range.RangeType.GREATER_THAN_OR_EQUALS;
    }

    private static boolean upperInclusive(Range range) {
        Range.RangeType type = range.getRangeType();
        return type == Range.RangeType.BETWEEN
                || type == Range.RangeType.EXACT
                || type == Range.RangeType.LESS_THAN_OR_EQUALS;
    }

    private static Map<String, Object> bound(RangeValue value, boolean inclusive) {
        if (value == null) {
            return null;
        }
        return Protocol.object(
                "value", value.toString(),
                "precision", value.getPrecision(),
                "inclusive", inclusive);
    }

    /** Normalizes a whole page specification. */
    public static Map<String, Object> page(PageSpec pageSpec) {
        List<Map<String, Object>> objects = new ArrayList<>();
        List<Map.Entry<String, Locator>> entries = new ArrayList<>(pageSpec.getObjects().entrySet());
        entries.sort(Comparator.comparing(Map.Entry::getKey));
        for (Map.Entry<String, Locator> entry : entries) {
            objects.add(locator(entry.getKey(), entry.getValue()));
        }
        List<Map<String, Object>> sections = new ArrayList<>();
        for (PageSection section : pageSpec.getSections()) {
            sections.add(section(section));
        }
        return Protocol.object("kind", "page", "objects", objects, "sections", sections);
    }

    private static Map<String, Object> locator(String name, Locator locator) {
        if (locator == null) {
            throw new Observations.Unsupported("object " + name + " has no locator");
        }
        if (hasPositioning(locator) || hasIndex(locator)) {
            throw new Observations.Unsupported(
                    "locator corrections, parents, and indexes are not modelled");
        }
        return Protocol.object(
                "name", name,
                "locator_type", locator.getLocatorType(),
                "locator_value", locator.getLocatorValue());
    }

    private static boolean hasPositioning(Locator locator) {
        return locator.getCorrections() != null || locator.getParent() != null;
    }

    private static boolean hasIndex(Locator locator) {
        return locator.getIndex() != 0;
    }

    private static Map<String, Object> section(PageSection section) {
        List<Map<String, Object>> objects = sectionObjects(section.getObjects());
        List<Map<String, Object>> nested = nestedSections(section.getSections());
        return Protocol.object(
                "name", section.getName() == null ? "" : section.getName(),
                "objects", objects,
                "sections", nested);
    }

    private static List<Map<String, Object>> sectionObjects(List<ObjectSpecs> objectSpecs) {
        List<Map<String, Object>> objects = new ArrayList<>();
        if (objectSpecs != null) {
            for (ObjectSpecs specs : objectSpecs) {
                objects.add(object(specs));
            }
        }
        return objects;
    }

    private static List<Map<String, Object>> nestedSections(List<PageSection> children) {
        List<Map<String, Object>> nested = new ArrayList<>();
        if (children != null) {
            for (PageSection child : children) {
                nested.add(section(child));
            }
        }
        return nested;
    }

    private static Map<String, Object> object(ObjectSpecs objectSpecs) {
        if (objectSpecs.getSpecGroups() != null && !objectSpecs.getSpecGroups().isEmpty()) {
            throw new Observations.Unsupported("specification groups are not modelled");
        }
        List<Map<String, Object>> specs = new ArrayList<>();
        if (objectSpecs.getSpecs() != null) {
            for (Spec spec : objectSpecs.getSpecs()) {
                specs.add(line(spec));
            }
        }
        return Protocol.object("name", objectSpecs.getObjectName(), "specs", specs);
    }
}