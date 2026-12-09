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

/** Projects Galen's parsed objects into the normalized comparison schema. */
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
        if (originalText != null) {
            String[] parts = originalText.trim().split("\\s+", 2);
            if (parts.length > 1 && parts[1].startsWith("~")) {
                return "approximate";
            }
        }
        Range.RangeType type = range.getRangeType();
        if (type == Range.RangeType.EXACT) {
            return "exact";
        }
        if (type == Range.RangeType.BETWEEN) {
            return "between";
        }
        if (type == Range.RangeType.GREATER_THAN) {
            return "greater_than";
        }
        if (type == Range.RangeType.GREATER_THAN_OR_EQUALS) {
            return "greater_than_or_equals";
        }
        if (type == Range.RangeType.LESS_THAN) {
            return "less_than";
        }
        if (type == Range.RangeType.LESS_THAN_OR_EQUALS) {
            return "less_than_or_equals";
        }
        throw new Observations.Unsupported("unknown range type: " + type);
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
        if (locator.getCorrections() != null || locator.getParent() != null
                || locator.getIndex() != 0) {
            throw new Observations.Unsupported(
                    "locator corrections, parents, and indexes are not modelled");
        }
        return Protocol.object(
                "name", name,
                "locator_type", locator.getLocatorType(),
                "locator_value", locator.getLocatorValue());
    }

    private static Map<String, Object> section(PageSection section) {
        List<Map<String, Object>> objects = new ArrayList<>();
        if (section.getObjects() != null) {
            for (ObjectSpecs objectSpecs : section.getObjects()) {
                objects.add(object(objectSpecs));
            }
        }
        List<Map<String, Object>> nested = new ArrayList<>();
        if (section.getSections() != null) {
            for (PageSection child : section.getSections()) {
                nested.add(section(child));
            }
        }
        return Protocol.object(
                "name", section.getName() == null ? "" : section.getName(),
                "objects", objects,
                "sections", nested);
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